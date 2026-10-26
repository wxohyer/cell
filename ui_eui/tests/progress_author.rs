use cell_ui::{LayoutBudget, UiLayoutNode};
use cell_ui_eui::lowering::UiTree;
use eui::{ProgressBar, ProgressKind, ProgressSize, StyleSheet, UiScene};
use std::collections::BTreeMap;

#[test]
fn progress_author_lowering_keeps_control_size_kind_and_numeric_value() {
    for attributes in [
        vec![("type", "circle"), ("size", "small"), ("value", "62")],
        vec![("value", "37")],
    ] {
        let mut node: UiLayoutNode<String> = UiLayoutNode::new("ProgressBar");
        node.name = "progress".into();
        node.attributes = attributes
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let root = node.id;
        let nodes = BTreeMap::from([(root, node)]);
        let tree = UiTree {
            root,
            nodes: &nodes,
            title: "Progress",
            stylesheet: "",
        };
        let registry = cell_ui_eui::author_registry();
        let parts = tree.parts(&registry, LayoutBudget::default()).unwrap();
        assert_eq!(parts.len(), 1);
        let element = &parts[0].document.root;
        for (key, value) in &attributes {
            assert_eq!(element.attribute(key), Some(*value));
        }
        let mut output = parts[0]
            .document
            .build(&StyleSheet::parse("").unwrap(), &registry)
            .unwrap();
        let id = output.id("progress").unwrap();
        let scene = UiScene::from_boxed(output.take_root());
        scene
            .with_widget(id, |widget| {
                let progress = widget.as_any().downcast_ref::<ProgressBar>().unwrap();
                if attributes.len() > 1 {
                    assert_eq!(progress.kind(), ProgressKind::Circle);
                    assert_eq!(progress.config().size, ProgressSize::Small);
                    assert_eq!(progress.value(), 62.);
                } else {
                    assert_eq!(progress.kind(), ProgressKind::Line);
                    assert_eq!(progress.value(), 37.);
                }
            })
            .unwrap();
    }
}

#[test]
fn invalid_progress_author_candidate_is_rejected_before_widget_construction() {
    for attributes in [
        vec![("steps", "257")],
        vec![("size", "giant")],
        vec![("type", "donut")],
        vec![("unknown-progress", "1")],
        vec![("stroke-gradient", "90|0.8:#1677ff,0.2:#52c41a")],
    ] {
        let mut node: UiLayoutNode<String> = UiLayoutNode::new("ProgressBar");
        node.attributes = attributes
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let root = node.id;
        let nodes = BTreeMap::from([(root, node)]);
        assert!(
            UiTree {
                root,
                nodes: &nodes,
                title: "Progress",
                stylesheet: ""
            }
            .validate(&cell_ui_eui::author_registry(), LayoutBudget::default())
            .is_err()
        );
    }
}
