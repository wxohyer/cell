//! Blueprint author node projection for the shared hierarchy Widget.
use crate::author_members::{AuthorMemberSelection, DeclarationContext, MemberCategory};
use blueprint_editor::{BlueprintDefinition, GraphTarget, InterfaceKind};
use blueprint_editor::{BlueprintEditor, NodeTemplate};
use eui::{TreeNode, TreeNodeIcon};

fn member_key(context: DeclarationContext, category: &str, id: impl std::fmt::Display) -> String {
    format!(
        "member/{}/{}/{category}/{id}",
        context.asset, context.definition
    )
}

/// Definition declarations complement the existing node tree, including empty definitions.
pub fn member_roots(
    context: DeclarationContext,
    definition: &BlueprintDefinition,
) -> Vec<TreeNode> {
    if context.definition != definition.id {
        return vec![];
    }
    let mut roots = vec![];
    for (label, category, kind) in [
        ("函数", "function", InterfaceKind::Function),
        ("异步任务", "task", InterfaceKind::Task),
    ] {
        let mut root = TreeNode::new(label)
            .with_key(member_key(context, category, "root"))
            .with_icon(TreeNodeIcon::reference(
                cell_icons::builtin::editor::FUNCTION,
            ));
        root.add_child(
            TreeNode::new(format!("新建{label}")).with_key(member_key(context, category, "new")),
        );
        for item in definition
            .interfaces
            .iter()
            .filter(|item| item.kind == kind)
        {
            let key = member_key(context, category, item.id);
            let mut node = TreeNode::new(&item.name)
                .with_key(&key)
                .with_secondary(format!(
                    "{} 输入 · {} 输出",
                    item.inputs.len(),
                    item.outputs.len()
                ))
                .with_icon(TreeNodeIcon::reference(
                    cell_icons::builtin::editor::FUNCTION,
                ));
            for (side, ports) in [("输入", &item.inputs), ("输出", &item.outputs)] {
                for port in ports {
                    node.add_child(
                        TreeNode::new(format!("{side} · {}", port.name))
                            .with_key(format!("{key}/port/{}", port.id))
                            .with_secondary(format!("{:?}", port.data_type)),
                    );
                }
            }
            root.add_child(node);
        }
        roots.push(root);
    }
    let mut variables = TreeNode::new("实例变量")
        .with_key(member_key(context, "variable", "root"))
        .with_icon(TreeNodeIcon::reference(
            cell_icons::builtin::editor::VARIABLE,
        ));
    variables
        .add_child(TreeNode::new("新建实例变量").with_key(member_key(context, "variable", "new")));
    for item in &definition.variables {
        variables.add_child(
            TreeNode::new(&item.name)
                .with_key(member_key(context, "variable", item.id))
                .with_secondary(format!("{:?}", item.data_type))
                .with_icon(TreeNodeIcon::reference(
                    cell_icons::builtin::editor::VARIABLE,
                )),
        );
    }
    roots.push(variables);
    if let Some(graph) = context
        .graph
        .and_then(|id| definition.graphs.iter().find(|g| g.id == id))
    {
        let mut locals = TreeNode::new("图局部变量").with_key(member_key(context, "local", "root"));
        locals.add_child(
            TreeNode::new("新建图局部变量").with_key(member_key(context, "local", "new")),
        );
        for item in &graph.locals {
            locals.add_child(
                TreeNode::new(&item.name)
                    .with_key(member_key(context, "local", item.id))
                    .with_secondary(format!("{:?}", item.data_type))
                    .with_icon(TreeNodeIcon::reference(
                        cell_icons::builtin::editor::VARIABLE,
                    )),
            );
        }
        roots.push(locals);
    }
    roots
}

/// Resolve only keys generated from the current lease and actual declarations.
pub fn member_selection(
    context: DeclarationContext,
    definition: &BlueprintDefinition,
    key: &str,
) -> Option<AuthorMemberSelection> {
    if context.definition != definition.id {
        return None;
    }
    let selection = |category, target, graph| AuthorMemberSelection {
        context,
        category,
        target,
        graph,
    };
    for (category, label) in [
        (MemberCategory::Function, "function"),
        (MemberCategory::Task, "task"),
        (MemberCategory::Variable, "variable"),
        (MemberCategory::Local, "local"),
    ] {
        if key == member_key(context, label, "new")
            && (category != MemberCategory::Local || context.graph.is_some())
        {
            return Some(selection(category, None, None));
        }
    }
    let doc = context.asset.into_raw();
    let def = definition.id;
    for item in &definition.interfaces {
        let (category, label) = match item.kind {
            InterfaceKind::Function => (MemberCategory::Function, "function"),
            InterfaceKind::Task => (MemberCategory::Task, "task"),
            _ => continue,
        };
        let root = member_key(context, label, item.id);
        if key == root
            || item
                .inputs
                .iter()
                .chain(&item.outputs)
                .any(|p| key == format!("{root}/port/{}", p.id))
        {
            return Some(selection(
                category,
                Some(blueprint_editor::behavior::member_ref(
                    doc,
                    def,
                    "interfaces",
                    item.id,
                )),
                item.graph.map(|graph| GraphTarget::Definition {
                    definition: def,
                    graph,
                }),
            ));
        }
    }
    for item in &definition.variables {
        if key == member_key(context, "variable", item.id) {
            return Some(selection(
                MemberCategory::Variable,
                Some(blueprint_editor::behavior::member_ref(
                    doc,
                    def,
                    "variables",
                    item.id,
                )),
                None,
            ));
        }
    }
    if let Some(graph) = context
        .graph
        .and_then(|id| definition.graphs.iter().find(|g| g.id == id))
    {
        for item in &graph.locals {
            if key == member_key(context, "local", item.id) {
                return Some(selection(
                    MemberCategory::Local,
                    Some(blueprint_editor::local_authoring::local_ref(
                        doc, def, graph.id, item.id,
                    )),
                    None,
                ));
            }
        }
    }
    None
}

pub fn roots_with_members(
    document: &BlueprintEditor,
    context: DeclarationContext,
    definition: &BlueprintDefinition,
) -> Vec<TreeNode> {
    let mut result = member_roots(context, definition);
    let mut canvas = TreeNode::new("当前画布节点").with_key("blueprint.canvas.nodes");
    for node in roots(document) {
        canvas.add_child(node);
    }
    result.push(canvas);
    result
}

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
