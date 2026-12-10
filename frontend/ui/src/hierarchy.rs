//! 将 UI 作者布局树只读投影到共用层级控件。
use cell_icons::IconRef;
use eui::{TreeNode, TreeNodeIcon};
use math::Color32;
#[allow(unused_imports)]
use ui_editor::layout_document::IntoStoredSlot;
use ui_editor::{UiNodeId, layout_document::LayoutDocument};

pub fn roots(document: &LayoutDocument) -> Vec<TreeNode> {
    fn icon(tag: &str) -> IconRef {
        let icon = crate::author_view::author_widget_icon(tag);
        if icon == cell_icons::builtin::editor::NODE {
            cell_icons::builtin::resources::COMPONENT
        } else {
            icon
        }
    }
    fn build(
        document: &LayoutDocument,
        id: UiNodeId,
        depth: usize,
        parent_hidden: bool,
    ) -> Option<TreeNode> {
        if depth > 128 {
            return None;
        }
        let node = document.nodes.get(&id)?;
        let label = if node.name.is_empty() {
            &node.tag
        } else {
            &node.name
        };
        let own_hidden = !node.visible;
        let effective_hidden = parent_hidden || own_hidden;
        let mut projected = TreeNode::new(label)
            .with_key(id.to_string())
            .with_secondary(&node.tag)
            .with_icon(TreeNodeIcon::reference(icon(&node.tag)));
        if id != document.root || own_hidden {
            projected = projected.with_row_action(
                IconRef::from_static(if effective_hidden {
                    "cell/actions/hidden"
                } else {
                    "cell/actions/visibility"
                }),
                format!(
                    "{} {}",
                    if parent_hidden {
                        "父节点已隐藏"
                    } else if own_hidden {
                        "显示"
                    } else {
                        "隐藏"
                    },
                    label
                ),
                !parent_hidden,
            );
        }
        if effective_hidden {
            projected.icon_color = Some(Color32::from_rgb(118, 132, 147));
        }
        let mut children = Vec::with_capacity(node.children.len());
        for link in &node.children {
            if let Some(child) = build(document, link.child, depth + 1, effective_hidden) {
                children.push(child);
            }
        }
        projected.children = children;
        Some(projected)
    }
    build(document, document.root, 0, false).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{WidgetFactoryRegistry, layout::AnchorSlot};
    use ui_editor::layout_document::{LayoutBudget, UiLayoutNode};

    #[test]
    fn author_child_order_and_stable_keys_are_projected() {
        let registry = WidgetFactoryRegistry::new();
        let mut document = LayoutDocument::new("UI", UiLayoutNode::new("AnchorPanel"));
        let first = document
            .add_node(
                document.root,
                0,
                UiLayoutNode::new("Button"),
                AnchorSlot::default().into_stored(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let second = document
            .add_node(
                document.root,
                1,
                UiLayoutNode::new("Label"),
                AnchorSlot::default().into_stored(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let projected = roots(&document);
        assert_eq!(projected[0].key, document.root.to_string());
        assert_eq!(
            projected[0]
                .children
                .iter()
                .map(|node| node.key.clone())
                .collect::<Vec<_>>(),
            vec![first.to_string(), second.to_string()]
        );
    }

    #[test]
    fn wide_projection_keeps_order_when_a_child_link_is_missing() {
        let registry = WidgetFactoryRegistry::new();
        let mut document = LayoutDocument::new("UI", UiLayoutNode::new("AnchorPanel"));
        let children = (0..65)
            .map(|index| {
                document
                    .add_node(
                        document.root,
                        index,
                        UiLayoutNode::new("Label"),
                        AnchorSlot::default().into_stored(),
                        &registry,
                        LayoutBudget::default(),
                    )
                    .unwrap()
            })
            .collect::<Vec<_>>();
        // 验证子节点缺失时的防御性投影。
        // 父边仍处于原顺序中；后续有效子节点必须继续显示。
        document.nodes.remove(&children[32]);
        let projected = roots(&document);
        let keys = projected[0]
            .children
            .iter()
            .map(|node| node.key.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            keys,
            children
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != 32)
                .map(|(_, id)| id.to_string())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn widget_specific_icons_keep_component_fallback() {
        let icon = |tag: &str| {
            let document = LayoutDocument::new("icons", UiLayoutNode::new(tag));
            let mut nodes = roots(&document);
            let Some(TreeNodeIcon::Ref(icon)) = nodes.remove(0).icon else {
                panic!("UI hierarchy requires an icon ref");
            };
            icon.as_str().to_owned()
        };
        assert_eq!(icon("Label"), "cell/widgets/label");
        assert_eq!(icon("Button"), "cell/widgets/button");
        for tag in [
            "Frame",
            "FrameContainer",
            "AnchorPanel",
            "OverlayPanel",
            "SizeBox",
            "Visibility",
            "DockPanel",
            "GridPanel",
            "UniformGridPanel",
            "WrapBox",
            "ScrollView",
            "InputNumber",
            "Checkbox",
            "Switch",
            "VBox",
            "HBox",
            "CanvasPanel",
            "Text",
            "VerticalBox",
            "HorizontalBox",
        ] {
            assert_eq!(
                icon(tag),
                crate::author_view::author_widget_icon(tag).as_str()
            );
        }
        assert_eq!(icon("UnknownWidget"), "cell/resources/component");
    }

    #[test]
    fn visibility_row_action_and_dimmed_icon_track_node_and_parent_state() {
        let registry = WidgetFactoryRegistry::new();
        let mut document = LayoutDocument::new("UI", UiLayoutNode::new("AnchorPanel"));
        let panel = document
            .add_node(
                document.root,
                0,
                UiLayoutNode::new("AnchorPanel"),
                AnchorSlot::default().into_stored(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let _child = document
            .add_node(
                panel,
                0,
                UiLayoutNode::new("Button"),
                AnchorSlot::default().into_stored(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let visible_roots = roots(&document);
        assert!(visible_roots[0].icon_color.is_none());
        assert!(visible_roots[0].children[0].icon_color.is_none());
        assert!(visible_roots[0].children[0].children[0].icon_color.is_none());
        assert!(!visible_roots[0].same_row_action(&visible_roots[0].children[0]));

        document.nodes.get_mut(&panel).unwrap().visible = false;
        let hidden_roots = roots(&document);
        assert!(hidden_roots[0].icon_color.is_none());
        assert!(hidden_roots[0].children[0].icon_color.is_some());
        assert!(hidden_roots[0].children[0].children[0].icon_color.is_some());
        assert!(!visible_roots[0].children[0].same_row_action(&hidden_roots[0].children[0]));
        assert!(
            !visible_roots[0].children[0].children[0]
                .same_row_action(&hidden_roots[0].children[0].children[0])
        );
    }
}
