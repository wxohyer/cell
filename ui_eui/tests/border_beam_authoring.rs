#![cfg(feature = "border-beam")]
//! 流光装饰通过正式中立 UI 树接入；测试不创建另一套作者或布局数据。

use cell_ui::{ChildLink, LayoutBudget, StoredSlot, UiLayoutNode};
use cell_ui_eui::lowering::UiTree;
use eui::{BorderBeam, StyleSheet, UiScene};
use std::collections::BTreeMap;

/// 使用真正的 Single 内容边建立作者节点，保留内容身份和父边布局。
fn nodes(
    attributes: &[(&str, &str)],
) -> (
    cell_ui::UiNodeId,
    BTreeMap<cell_ui::UiNodeId, UiLayoutNode<String>>,
) {
    let mut beam = UiLayoutNode::new("BorderBeam");
    beam.name = "beam".into();
    beam.attributes = attributes
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let mut content = UiLayoutNode::new("Label");
    content.name = "content".into();
    content.text = "真实内容".into();
    beam.children.push(ChildLink {
        public_slot: None,
        child: content.id,
        slot: StoredSlot::Content {},
    });
    (
        beam.id,
        BTreeMap::from([(beam.id, beam), (content.id, content)]),
    )
}

#[test]
fn beam_size_survives_author_lowering_and_uses_the_same_runtime_widget() {
    for (attributes, stylesheet) in [
        (vec![("size", "120px"), ("count", "2")], ""),
        (vec![], "BorderBeam { size: 120px; count: 2; }"),
    ] {
        let (root, nodes) = nodes(&attributes);
        let content = nodes[&root].children[0].child;
        let registry = cell_ui_eui::author_registry();
        let tree = UiTree {
            root,
            nodes: &nodes,
            title: "BorderBeam",
            stylesheet,
        };
        let parts = tree.parts(&registry, LayoutBudget::default()).unwrap();
        assert_eq!(parts.len(), 1);
        if !attributes.is_empty() {
            assert_eq!(parts[0].document.root.attribute("size"), Some("120px"));
        }
        assert!(parts[0].sources.values().any(|id| *id == content));
        let mut output = parts[0]
            .document
            .build(&StyleSheet::parse(stylesheet).unwrap(), &registry)
            .unwrap();
        let id = output.id("beam").unwrap();
        let content_id = output.id("content").unwrap();
        let scene = UiScene::from_boxed(output.take_root());
        scene
            .with_widget(id, |widget| {
                let beam = widget.as_any().downcast_ref::<BorderBeam>().unwrap();
                assert_eq!(beam.config().size, 120.);
                assert_eq!(beam.config().count, 2);
            })
            .unwrap();
        assert!(scene.with_widget(content_id, |_| ()).is_some());
    }
}

#[test]
fn invalid_parameters_and_single_content_edges_fail_before_runtime_construction() {
    let registry = cell_ui_eui::author_registry();
    for attributes in [
        vec![("count", "17")],
        vec![("size", "4097")],
        vec![("duration", "6s")],
        vec![("color", "#红红")],
    ] {
        let (root, nodes) = nodes(&attributes);
        assert!(
            UiTree {
                root,
                nodes: &nodes,
                title: "BorderBeam",
                stylesheet: ""
            }
            .validate(&registry, LayoutBudget::default())
            .is_err()
        );
    }
    let (root, mut no_content) = nodes(&[]);
    let content = no_content
        .get_mut(&root)
        .unwrap()
        .children
        .pop()
        .unwrap()
        .child;
    no_content.remove(&content);
    assert!(
        UiTree {
            root,
            nodes: &no_content,
            title: "BorderBeam",
            stylesheet: ""
        }
        .validate(&registry, LayoutBudget::default())
        .is_err()
    );
    let (root, mut wrong_slot) = nodes(&[]);
    wrong_slot.get_mut(&root).unwrap().children[0].slot = StoredSlot::grid(0, 0);
    assert!(
        UiTree {
            root,
            nodes: &wrong_slot,
            title: "BorderBeam",
            stylesheet: ""
        }
        .validate(&registry, LayoutBudget::default())
        .is_err()
    );
}
