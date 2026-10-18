use super::*;
use crate::resource_proxy::{UiResourceProxy, UiResourceProxyLease, UiResourceProxyView};
use eui::{OverlayPanel, OverlaySlot};
#[allow(unused_imports)]
use ui_editor::layout_document::IntoStoredSlot;
use ui_editor::layout_document::{ChildLink, LayoutDocument, UiLayoutNode};
use ui_editor::resource_instance::{
    UiPublicSlot, UiResourceInstance, UiSlotCardinality, UiSlotLayout,
};
fn caller() -> (RuntimeUiInstance, UiNodeId, UiNodeId) {
    let registry = WidgetFactoryRegistry::default();
    let mut ids = SystemIdGenerator;
    let mut doc = LayoutDocument::new("caller", UiLayoutNode::new("OverlayPanel"));
    let mut anchor = UiLayoutNode::new("ResourceInstance");
    let anchor_id = anchor.id;
    anchor.resource_instance = Some(UiResourceInstance {
        instance: ids.generate(),
        resource: cell_project::ProjectDomainAssetReference {
            asset: ids.generate(),
            expected_kind: Some(db::AssetKind::Custom("ui".into())),
            pinned_revision: None,
        },
        properties: Default::default(),
    });
    let mut field = UiLayoutNode::new("TextInput");
    field.text = "caller".into();
    let field_id = field.id;
    anchor.children.push(ChildLink {
        child: field_id,
        slot: eui::LinearSlot::default().into_stored(),
        public_slot: Some(ids.generate()),
    });
    doc.nodes.insert(field_id, field);
    doc.nodes.insert(anchor_id, anchor);
    doc.nodes
        .get_mut(&doc.root)
        .unwrap()
        .children
        .push(ChildLink {
            child: anchor_id,
            slot: OverlaySlot::default().into_stored(),
            public_slot: None,
        });
    let prepared = PreparedUiDocument::from_layout(&doc, 0, &registry, Default::default()).unwrap();
    assert_eq!(prepared.parts.len(), 1);
    assert_eq!(prepared.node_ids().len(), 3);
    let mut driver = RuntimeUiInstance::build(
        &prepared,
        &registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::default(),
    )
    .unwrap();
    driver.set_input_gate(RuntimeInputGate::Running).unwrap();
    driver.arrange(Vec2::new(600., 300.)).unwrap();
    driver.arrange_view(field_id, Vec2::new(200., 40.)).unwrap();
    (driver, anchor_id, field_id)
}
#[test]
fn caller_partition_has_one_model_and_one_node_registration_across_views() {
    let (mut driver, anchor, field) = caller();
    assert_eq!(driver.node_ids().len(), 3);
    assert!(
        driver
            .main_scene()
            .with_widget(driver.widget_for(field).unwrap(), |_| ())
            .is_none()
    );
    assert!(driver.resource_proxy(anchor).is_some());
    assert_eq!(driver.get_text(field).unwrap(), "caller");
    driver.set_text(field, "changed").unwrap();
    assert_eq!(driver.get_text(field).unwrap(), "changed");
    assert_eq!(driver.current_view(), driver.main_view());
    let source = driver.view_lease(field).unwrap();
    driver.focus_view(field).unwrap();
    driver.set_host_focus(true).unwrap();
    let widget = driver.widget_for(field).unwrap();
    let result = driver
        .perform_proxy_semantics(
            Vec2::new(200., 40.),
            widget,
            eui::SemanticsAction::SetValue("input".into()),
            source,
        )
        .unwrap();
    assert_eq!(result.events.len(), 1);
    assert_eq!(result.events[0].source, field);
    assert_eq!(driver.get_text(field).unwrap(), "input");
    let lease = driver.input_lease();
    driver.focus_view(driver.main_view()).unwrap();
    assert_ne!(lease, driver.input_lease());
    assert!(driver.composition_lease().is_none());
    assert_eq!(driver.get_text(field).unwrap(), "input");
}
#[test]
fn retained_proxy_hit_uses_overlay_order_and_retires_geometry_source() {
    let (mut child, _, field) = caller();
    child.focus_view(field).unwrap();
    child.set_host_focus(true).unwrap();
    let frame = child.arrange_view(field, Vec2::new(100., 40.)).unwrap();
    let source = child.input_lease();
    let view = UiResourceProxyView::default();
    view.publish(
        UiResourceProxyLease {
            namespace: eui::WidgetId::new_v4(),
            mount_generation: 1,
            input: child.input_lease(),
        },
        Vec2::new(100., 40.),
        frame.frame.mesh,
        child.scene().semantics_tree(),
        child.paint_revision(),
    )
    .unwrap();
    let mut root = OverlayPanel::new();
    let proxy = root
        .add_child(
            UiResourceProxy::new_widget(view.clone()),
            OverlaySlot {
                horizontal: eui::Align::Stretch,
                vertical: eui::Align::Stretch,
                ..Default::default()
            },
        )
        .unwrap();
    let blocker = root
        .add_child(
            Box::new(eui::Button::new("front")),
            OverlaySlot {
                item: eui::ItemLayout {
                    size: eui::LayoutSize {
                        width: eui::LayoutLength::Pixels(40.),
                        height: eui::LayoutLength::Pixels(30.),
                    },
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
    let mut scene = UiScene::new(root);
    scene.set_root_slot_layout(true);
    scene.update(Vec2::new(200., 80.), UiInput::default());
    assert_eq!(scene.hit_test_widget(Vec2::new(10., 10.)), Some(blocker));
    assert_eq!(scene.hit_test_widget(Vec2::new(100., 60.)), Some(proxy));
    assert_eq!(scene.hit_test_widget(Vec2::new(250., 60.)), None);
    assert!(view.geometry().generation > 1);
    child.set_host_focus(false).unwrap();
    child.set_host_focus(true).unwrap();
    assert!(source.same_view_generation(child.input_lease()));
    child.set_input_gate(RuntimeInputGate::Paused).unwrap();
    assert!(!source.same_view_generation(child.input_lease()));
}
#[test]
fn single_slot_replaces_runtime_default_without_changing_author_source() {
    let registry = WidgetFactoryRegistry::default();
    let mut ids = SystemIdGenerator;
    let mut doc = LayoutDocument::new("slot", UiLayoutNode::new("Frame"));
    let root = doc.root;
    let label = UiLayoutNode::new("OverlayPanel");
    let default_id = label.id;
    doc.nodes.insert(default_id, label);
    doc.nodes.get_mut(&root).unwrap().children.push(ChildLink {
        child: default_id,
        public_slot: None,
        slot: ui_editor::layout_document::StoredSlot::Content {},
    });
    let slot = ids.generate();
    doc.public_slots.insert(
        slot,
        UiPublicSlot {
            id: slot,
            name: "Body".into(),
            target: root,
            layout: UiSlotLayout::Content,
            cardinality: UiSlotCardinality::Single,
        },
    );
    let before = doc.clone();
    let prepared = PreparedUiDocument::from_layout(&doc, 0, &registry, Default::default()).unwrap();
    let mut driver = RuntimeUiInstance::build(
        &prepared,
        &registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::default(),
    )
    .unwrap();
    let view = UiResourceProxyView::default();
    driver
        .install_slot_contents(&[(
            slot,
            ChildLink {
                child: ids.generate(),
                public_slot: Some(slot),
                slot: ui_editor::layout_document::StoredSlot::Content {},
            },
            view,
        )])
        .unwrap();
    assert!(
        driver
            .scene()
            .with_widget(driver.widget_for(default_id).unwrap(), |_| ())
            .is_none()
    );
    assert_eq!(doc, before);
    driver.set_input_gate(RuntimeInputGate::Running).unwrap();
    driver.arrange(Vec2::new(100., 100.)).unwrap();
    assert!(
        driver
            .observe_automation()
            .unwrap()
            .nodes
            .iter()
            .all(|n| n.source != default_id)
    );
}
#[test]
fn retained_proxy_readonly_hit_respects_scroll_clip_without_focus_side_effects() {
    let (child, _, field) = caller();
    let view = UiResourceProxyView::default();
    view.publish(
        UiResourceProxyLease {
            namespace: eui::WidgetId::new_v4(),
            mount_generation: 1,
            input: child.view_lease(field).unwrap(),
        },
        Vec2::new(100., 100.),
        Default::default(),
        None,
        0,
    )
    .unwrap();
    let mut content = OverlayPanel::new();
    let proxy = content
        .add_child(
            UiResourceProxy::new_widget(view),
            OverlaySlot {
                item: eui::ItemLayout {
                    size: eui::LayoutSize {
                        width: eui::LayoutLength::Pixels(100.),
                        height: eui::LayoutLength::Pixels(100.),
                    },
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
    let mut scroll = eui::widgets::ScrollView::new();
    scroll.set_padding(Vec2::ZERO);
    scroll.set_content(Box::new(content));
    let mut root = OverlayPanel::new();
    root.add_child(
        Box::new(scroll),
        OverlaySlot {
            item: eui::ItemLayout {
                size: eui::LayoutSize {
                    width: eui::LayoutLength::Pixels(50.),
                    height: eui::LayoutLength::Pixels(30.),
                },
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    let mut scene = UiScene::new(root);
    scene.set_root_slot_layout(true);
    scene.update(Vec2::new(200., 80.), UiInput::default());
    let focus = scene.focus_generation();
    assert_eq!(scene.hit_test_widget(Vec2::new(10., 10.)), Some(proxy));
    assert_ne!(scene.hit_test_widget(Vec2::new(70., 10.)), Some(proxy));
    assert_ne!(scene.hit_test_widget(Vec2::new(10., 55.)), Some(proxy));
    assert_eq!(scene.focus_generation(), focus);
    assert!(scene.focused_widget().is_none());
}
#[test]
fn author_reference_has_readonly_placeholder_and_runtime_has_only_real_mount_proxy() {
    let (driver, anchor, _) = caller();
    let prepared = driver.prepared_document().clone();
    let registry = WidgetFactoryRegistry::default();
    let mut author = PreparedUiScene::build(
        &prepared,
        &registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::default(),
        false,
    )
    .unwrap();
    assert!(author.resource_views.is_empty());
    author
        .scene
        .update(Vec2::new(300., 100.), UiInput::default());
    let widget = author.widgets[&anchor];
    let size = author
        .scene
        .with_widget(widget, |widget| widget.preferred_size())
        .unwrap();
    assert!(size.x >= 160. && size.y >= 48.);
    let tree = author.scene.semantics_tree().unwrap();
    fn labels(node: &eui::SemanticsNode, out: &mut Vec<String>) {
        if let Some(label) = &node.semantics.label
            && label.contains("UI 资源引用")
        {
            assert!(node.semantics.read_only);
            assert!(
                node.semantics
                    .actions
                    .iter()
                    .all(|action| *action == eui::SemanticsActionKind::ScrollIntoView)
            );
            out.push(label.clone());
        }
        for child in &node.children {
            labels(child, out);
        }
    }
    let mut output = vec![];
    labels(&tree, &mut output);
    assert_eq!(output.len(), 1);
    let runtime = PreparedUiScene::build(
        &prepared,
        &registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::default(),
        true,
    )
    .unwrap();
    assert_eq!(runtime.resource_views.len(), 1);
    assert!(runtime.resource_views[&anchor].take_intents().is_empty());
    assert!(runtime.scene.semantics_tree().is_none_or(|tree| {
        let mut labels_out = vec![];
        labels(&tree, &mut labels_out);
        labels_out.is_empty()
    }));
}

#[test]
fn render_refresh_preserves_empty_preedit_receipt_until_same_batch_text_commit() {
    let (mut driver, _, field) = caller();
    driver.focus(field).unwrap();
    driver.set_host_focus(true).unwrap();
    driver
        .update_event(
            Vec2::new(200., 40.),
            UiInput::default(),
            UiEventKind::Ime(eui::UiImeEvent {
                preedit: "拼音".into(),
                cursor: None,
            }),
        )
        .unwrap();
    driver
        .update_event(
            Vec2::new(200., 40.),
            UiInput::default(),
            UiEventKind::Ime(eui::UiImeEvent {
                preedit: String::new(),
                cursor: None,
            }),
        )
        .unwrap();
    // The shared driver's private receipt is covered in Player's unit tests;
    // this adapter test verifies the real caller-owned view commit behavior.
    driver.refresh_view(field, None).unwrap();
    let frame = driver
        .update_event(
            Vec2::new(200., 40.),
            UiInput::default(),
            UiEventKind::Text(eui::UiTextEvent {
                text: "中文".into(),
            }),
        )
        .unwrap();
    assert_eq!(frame.events.len(), 1);
    assert!(driver.get_text(field).unwrap().contains("中文"));
}
