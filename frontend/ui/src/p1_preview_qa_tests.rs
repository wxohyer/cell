use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use eui::layout::{AnchorSlot, ItemLayout, LayoutLength, LayoutSize};
use ui_editor::layout_document::UiLayoutNode;
fn receipt(before: UiLayoutNode, after: UiLayoutNode, revision: u64) -> crate::UiPropertyReceipt {
    let mut ids = SequenceIdGenerator::new(982_700_000);
    crate::UiPropertyReceipt {
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: cell_project::ProjectRevision::INITIAL,
        before_revision: revision,
        after_revision: revision + 1,
        before_cursor: cell_project::ProjectEditCursor {
            session: ids.generate(),
            seq: revision,
        },
        after_cursor: cell_project::ProjectEditCursor {
            session: cell_id::SequenceIdGenerator::new(982_700_002).generate(),
            seq: revision + 1,
        },
        nodes: vec![crate::UiPropertyNodePatch { before, after }],
    }
}
#[test]
fn independent_property_projection_retains_widget_slot_css_and_visibility_geometry() {
    let registry = WidgetFactoryRegistry::default();
    let budget = LayoutBudget::default();
    let mut document =
        LayoutDocument::new("Independent P1 preview", UiLayoutNode::new("AnchorPanel"));
    document.stylesheet = "Label { font-size: 19; } #renamed { font-size: 23; }".into();
    let mut label = UiLayoutNode::new("Label");
    label.name = "initial".into();
    label.text = "before".into();
    let slot = AnchorSlot {
        item: ItemLayout {
            size: LayoutSize {
                width: LayoutLength::Pixels(120.),
                height: LayoutLength::Pixels(40.),
            },
            ..Default::default()
        },
        ..Default::default()
    }
    .into_stored();
    let node = document
        .add_node(document.root, 0, label, slot, &registry, budget)
        .unwrap();
    let mut preview = LayoutPreview::build(&document, 0, &registry, budget).unwrap();
    preview.arrange(Vec2::new(600., 400.)).unwrap();
    let widget = preview.widgets[&node];
    let epoch = preview.generation.epoch;
    let mut before = document.nodes[&node].clone();
    for revision in 0..6 {
        let mut after = before.clone();
        match revision {
            0 => after.text = "after中文😀".into(),
            1 => {
                after.attributes.insert("font-size".into(), "31".into());
            }
            2 => {
                after.attributes.remove("font-size");
            }
            3 => after.name = "renamed".into(),
            4 => after.visible = false,
            _ => after.visible = true,
        }
        let change = receipt(before.clone(), after.clone(), revision);
        preview.apply_property_receipt(&change, &registry).unwrap();
        assert_eq!(preview.widgets[&node], widget);
        assert_eq!(preview.generation.epoch, epoch);
        let geometry = preview.geometry().unwrap();
        assert_eq!(geometry.document_revision, revision + 1);
        assert_eq!(
            geometry.nodes[&node].actual_bounds.size(),
            Vec2::new(120., 40.)
        );
        assert_eq!(geometry.nodes[&node].visible, after.visible);
        let expected = match revision {
            1 => 31.,
            3.. => 23.,
            _ => 19.,
        };
        assert_eq!(
            preview.scene.with_widget(widget, |w| w
                .as_any()
                .downcast_ref::<eui::Label>()
                .unwrap()
                .style()
                .font_size),
            Some(expected)
        );
        assert!(
            preview.apply_property_receipt(&change, &registry).is_err(),
            "stale duplicate projection rejected"
        );
        before = after;
    }
}

#[test]
fn author_cursor_distinguishes_recurrent_revision_and_rejects_old_or_false_idempotent_receipt() {
    let (_, mut document) = crate::document::UiDocument::new_with_theme(
        &eui::Theme::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
    );
    let mut a = LayoutDocument::new("ABA", UiLayoutNode::new("Label"));
    a.nodes.get_mut(&a.root).unwrap().text = "A".into();
    let mut b = a.clone();
    b.nodes.get_mut(&b.root).unwrap().text = "B".into();
    let mut ids = SequenceIdGenerator::new(984_000_000);
    let session = ids.generate();
    let cursor = |seq| cell_project::ProjectEditCursor { session, seq };
    document.sync_author_with_cursor(Some(&a), 7, None, Some(cursor(10)));
    assert_eq!(
        document.views.preview_label_text(a.root).as_deref(),
        Some("A")
    );
    document.sync_author_with_cursor(Some(&b), 7, None, Some(cursor(12)));
    assert_eq!(
        document.views.preview_label_text(a.root).as_deref(),
        Some("B"),
        "same author revision is not same immutable root/cursor"
    );
    let mut stale = receipt(a.nodes[&a.root].clone(), a.nodes[&a.root].clone(), 7);
    stale.before_cursor = cursor(10);
    stale.after_cursor = cursor(11);
    assert!(!document.sync_property_receipt(&stale));
    stale.before_revision = 6;
    stale.after_revision = 7;
    stale.before_cursor = cursor(11);
    stale.after_cursor = cursor(12);
    assert!(
        !document.sync_property_receipt(&stale),
        "same after cursor cannot hide wrong accepted field image"
    );
    assert_eq!(
        document.views.preview_label_text(a.root).as_deref(),
        Some("B")
    );
    let mut next = b.nodes[&b.root].clone();
    next.text = "D".into();
    let mut valid = receipt(b.nodes[&b.root].clone(), next, 7);
    valid.before_cursor = cursor(12);
    valid.after_cursor = cursor(13);
    assert!(document.sync_property_receipt(&valid));
    assert_eq!(
        document.views.preview_label_text(a.root).as_deref(),
        Some("D")
    );
    assert!(
        document.sync_property_receipt(&valid),
        "exact duplicate source and after image is idempotent"
    );
}

#[test]
fn malformed_embedded_content_ids_reject_without_mutating_preview_or_author_cursor() {
    let (_, mut document) = crate::document::UiDocument::new_with_theme(
        &eui::Theme::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
    );
    let mut layout = LayoutDocument::new("Embedded guard", UiLayoutNode::new("Label"));
    layout.nodes.get_mut(&layout.root).unwrap().text = "unchanged".into();
    let mut ids = SequenceIdGenerator::new(985_300_000);
    let session = ids.generate();
    let cursor = |seq| cell_project::ProjectEditCursor { session, seq };
    let before = ui_editor::blueprint_incremental::NodeData::new(
        ids.generate(),
        blueprint_definition::NodeTemplate::Float,
    );
    let mut definition = blueprint_definition::BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let owner = definition.id;
    let mut data = blueprint_definition::GraphData::default();
    data.push_node(before.clone(), [0., 0.]);
    definition
        .graphs
        .push(blueprint_definition::GraphDefinition {
            id: graph,
            name: "guard".into(),
            locals: vec![],
            data,
        });
    layout.attachment = Some(blueprint_definition::BehaviorAttachment::from_inline(
        ids.generate(),
        blueprint_definition::EmbeddedBehavior {
            definition,
            slot: Default::default(),
        },
    ));
    document.sync_author_with_cursor(Some(&layout), 4, None, Some(cursor(8)));
    document.views.set_selection(Some(layout.root));
    let mut after = before.clone();
    after.id = ids.generate();
    let mut malformed = crate::UiEmbeddedContentReceipt {
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: cell_project::ProjectRevision::INITIAL,
        before_revision: 4,
        after_revision: 5,
        before_cursor: cursor(8),
        after_cursor: cursor(9),
        definition: owner,
        graph,
        nodes: vec![crate::UiEmbeddedContentNodePatch {
            before: before.clone(),
            after,
        }],
    };
    for duplicate in [false, true] {
        if duplicate {
            malformed.nodes = vec![
                crate::UiEmbeddedContentNodePatch {
                    before: before.clone(),
                    after: before.clone()
                };
                2
            ];
        }
        assert!(!document.views.apply_embedded_content_receipt(&malformed));
        assert_eq!(
            document.views.preview_label_text(layout.root).as_deref(),
            Some("unchanged")
        );
        assert_eq!(document.views.inspector_snapshot().unwrap().revision, 4);
    }
    // A real next property edge still consumes the original cursor/revision,
    // proving both rejected inputs left the accepted source binding untouched.
    let old = layout.nodes[&layout.root].clone();
    let mut next = old.clone();
    next.text = "valid next edge".into();
    let mut valid = receipt(old, next, 4);
    valid.before_cursor = cursor(8);
    valid.after_cursor = cursor(9);
    assert!(document.sync_property_receipt(&valid));
    assert_eq!(
        document.views.preview_label_text(layout.root).as_deref(),
        Some("valid next edge")
    );
}
