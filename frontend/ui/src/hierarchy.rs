//! UI author layout tree projection for the shared hierarchy Widget.
use cell_icons::IconRef;
use eui::{TreeNode, TreeNodeIcon};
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
    fn build(document: &LayoutDocument, id: UiNodeId, depth: usize) -> Option<TreeNode> {
        if depth > 128 {
            return None;
        }
        let node = document.nodes.get(&id)?;
        let mut projected = TreeNode::new(if node.name.is_empty() {
            &node.tag
        } else {
            &node.name
        })
        .with_key(id.to_string())
        .with_secondary(&node.tag)
        .with_icon(TreeNodeIcon::reference(icon(&node.tag)));
        projected.children = node
            .children
            .iter()
            .filter_map(|link| build(document, link.child, depth + 1))
            .collect();
        Some(projected)
    }
    build(document, document.root, 0).into_iter().collect()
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
}
