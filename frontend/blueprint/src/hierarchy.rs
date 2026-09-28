//! Blueprint author node projection for the shared hierarchy Widget.
use blueprint_editor::{BlueprintEditor, NodeTemplate};
use eui::{TreeNode, TreeNodeIcon};

pub fn roots(document: &BlueprintEditor) -> Vec<TreeNode> {
    document
        .nodes
        .iter()
        .map(|node| {
            TreeNode::new(&node.title)
                .with_key(node.id.to_string())
                .with_secondary(node.template.category().label())
                .with_icon(TreeNodeIcon::reference(match node.template {
                    NodeTemplate::BeginPlay
                    | NodeTemplate::EventParameter
                    | NodeTemplate::EmitEvent => cell_icons::builtin::editor::EVENT,
                    NodeTemplate::Branch | NodeTemplate::Compare | NodeTemplate::Not => {
                        cell_icons::builtin::editor::BRANCH
                    }
                    NodeTemplate::Delay
                    | NodeTemplate::WaitEvent
                    | NodeTemplate::HostTask
                    | NodeTemplate::CallTask => cell_icons::builtin::editor::DELAY,
                    NodeTemplate::Boolean => cell_icons::builtin::editor::BOOLEAN,
                    _ => cell_icons::builtin::editor::FUNCTION,
                }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_keep_author_node_order_and_complete_ids() {
        let mut document = BlueprintEditor::new();
        let branch = document.add_node(NodeTemplate::Branch, math::Vec2::ZERO);
        let value = document.add_node(NodeTemplate::Boolean, math::Vec2::new(20., 10.));
        let nodes = roots(&document);
        assert_eq!(
            nodes
                .iter()
                .map(|node| node.key.clone())
                .collect::<Vec<_>>(),
            vec![branch.to_string(), value.to_string()]
        );
        assert_eq!(nodes[0].label, document.nodes[0].title);
        assert_eq!(nodes[1].label, document.nodes[1].title);
    }
}
