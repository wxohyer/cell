use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
#[test]
fn stable_anchors_rebuild_only_the_new_parent_projection() {
    let mut ids = SequenceIdGenerator::new(3_819_000);
    let mut parent = UiLayoutNode::new_with_id("OverlayPanel", ids.generate());
    let slot =
        crate::layout_document::default_slot(&cell_ui_eui::author_registry(), &parent.tag).unwrap();
    for _ in 0..256 {
        parent.children.push(ChildLink {
            child: ids.generate(),
            slot,
            public_slot: None,
        });
    }
    let mut doc = LayoutDocument::new("tree", parent);
    for link in doc.nodes[&doc.root].children.clone() {
        doc.nodes
            .insert(link.child, UiLayoutNode::new_with_id("Label", link.child));
    }
    let parent = &doc.nodes[&doc.root];
    let before = CurrentTreeIndex::open(&doc);
    let mut after = before.clone();
    let first = parent.children[0].child;
    let old = *after.placement(first).unwrap();
    after.detach(old);
    let moved = after.at(parent.id, 255, old.link).unwrap();
    after.attach(moved).unwrap();
    assert_eq!(
        before.children(parent.id).collect::<Vec<_>>(),
        parent.children
    );
    assert!(std::ptr::eq(before.project_node(parent), parent));
    let projected = after.project_node(parent);
    assert_eq!(projected.children[..255], parent.children[1..]);
    assert_eq!(projected.children[255].child, first);
    let mut renamed = after.clone();
    let mut raw = node_shell(parent);
    raw.name = "changed".into();
    renamed.invalidate_node(parent.id);
    assert_eq!(renamed.project_node(&raw).name, "changed");
    assert_eq!(after.project_node(parent).name, parent.name);
    after.detach(moved);
    after.attach(old).unwrap();
    assert_eq!(after.project_node(parent).children, parent.children);
}
#[test]
fn edge_history_requires_explicit_null_at_list_boundary() {
    let mut ids = SequenceIdGenerator::new(3_620_000);
    let edge = EdgePlacement {
        parent: ids.generate(),
        previous: None,
        next: None,
        link: ChildLink {
            public_slot: None,
            child: ids.generate(),
            slot: StoredSlot::Content {},
        },
    };
    let mut wire = serde_json::to_value(edge).unwrap();
    assert!(serde_json::from_value::<EdgePlacement>(wire.clone()).is_ok());
    wire.as_object_mut().unwrap().remove("previous");
    assert!(serde_json::from_value::<EdgePlacement>(wire).is_err());
}

#[path = "tests/clipboard.rs"]
mod clipboard;
