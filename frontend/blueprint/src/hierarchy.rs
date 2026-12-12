//! 将蓝图作者节点投影到共享层级 Widget。
use crate::author_members::{AuthorMemberSelection, DeclarationContext, MemberCategory};
use crate::blueprint_surface::variable_access::{variable_access_title, variable_access_titles};
use blueprint_editor::{BlueprintDefinition, FunctionPurity, GraphTarget, InterfaceKind};
use blueprint_editor::{BlueprintEditor, NodeTemplate};
use eui::{TreeNode, TreeNodeIcon};

fn member_key(context: DeclarationContext, category: &str, id: impl std::fmt::Display) -> String {
    format!(
        "member/{}/{}/{category}/{id}",
        context.asset, context.definition
    )
}

/// Definition 声明补充已有节点树，包括空定义。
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
            .with_icon(TreeNodeIcon::reference(if kind == InterfaceKind::Task {
                cell_icons::builtin::editor::FUNCTION_ASYNC
            } else {
                cell_icons::builtin::editor::FUNCTION
            }));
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
                    if item.kind == InterfaceKind::Task {
                        cell_icons::builtin::editor::FUNCTION_ASYNC
                    } else if item.purity == FunctionPurity::Pure {
                        cell_icons::builtin::editor::FUNCTION_PURE
                    } else {
                        cell_icons::builtin::editor::FUNCTION
                    },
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
            cell_icons::builtin::editor::INSTANCE_VARIABLE,
        ));
    variables
        .add_child(TreeNode::new("新建实例变量").with_key(member_key(context, "variable", "new")));
    for item in &definition.variables {
        variables.add_child(
            TreeNode::new(&item.name)
                .with_key(member_key(context, "variable", item.id))
                .with_secondary(format!("{:?}", item.data_type))
                .with_icon(TreeNodeIcon::reference(
                    cell_icons::builtin::editor::INSTANCE_VARIABLE,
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

/// 只解析当前租约及实际声明生成的键。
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
    for node in canvas_roots_for_graph(document, Some(definition), context.graph) {
        canvas.add_child(node);
    }
    result.push(canvas);
    result
}

pub fn roots(document: &BlueprintEditor) -> Vec<TreeNode> {
    canvas_roots(document, None)
}

/// Show bound variable names from the same author snapshot as the canvas.
pub fn canvas_roots(
    document: &BlueprintEditor,
    definition: Option<&BlueprintDefinition>,
) -> Vec<TreeNode> {
    canvas_roots_for_graph(document, definition, None)
}

pub fn canvas_roots_for_graph(
    document: &BlueprintEditor,
    definition: Option<&BlueprintDefinition>,
    graph: Option<blueprint_editor::GraphId>,
) -> Vec<TreeNode> {
    let names = definition.map(|def| variable_access_titles(def, graph));
    document
        .nodes
        .iter()
        .map(|node| {
            let title = names
                .as_ref()
                .and_then(|names| variable_access_title(node, names))
                .unwrap_or(&node.title);
            TreeNode::new(title)
                .with_key(node.id.to_string())
                .with_secondary(node.template.category().label())
                .with_icon(TreeNodeIcon::reference(match node.template {
                    NodeTemplate::BeginPlay
                    | NodeTemplate::EventParameter
                    | NodeTemplate::EmitEvent => cell_icons::builtin::editor::EVENT,
                    NodeTemplate::Branch | NodeTemplate::Compare | NodeTemplate::Not => {
                        cell_icons::builtin::editor::BRANCH
                    }
                    NodeTemplate::HostTask | NodeTemplate::CallTask => {
                        cell_icons::builtin::editor::FUNCTION_ASYNC
                    }
                    NodeTemplate::Delay | NodeTemplate::WaitEvent => {
                        cell_icons::builtin::editor::DELAY
                    }
                    NodeTemplate::GetVariable | NodeTemplate::SetVariable => {
                        cell_icons::builtin::editor::INSTANCE_VARIABLE
                    }
                    NodeTemplate::GetLocal | NodeTemplate::SetLocal => {
                        cell_icons::builtin::editor::VARIABLE
                    }
                    NodeTemplate::Boolean => cell_icons::builtin::editor::BOOLEAN,
                    _ => crate::blueprint_paint::flow_control_icon(node.template)
                        .unwrap_or(cell_icons::builtin::editor::FUNCTION),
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
    #[test]
    fn hierarchy_distinguishes_sync_pure_async_instance_and_local_without_changing_delay() {
        use blueprint_editor::{
            AuthorValue, GraphDefinition, InterfaceDeclaration, InterfaceVisibility,
            LocalVariableDeclaration, PinType, VariableDeclaration,
        };
        use cell_icons::builtin::editor as icons;
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(9910080);
        let mut definition = BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        definition.graphs.push(GraphDefinition {
            id: graph,
            name: "Main".into(),
            data: BlueprintEditor::new().to_graph_data().unwrap(),
            locals: vec![LocalVariableDeclaration {
                id: ids.generate(),
                name: "local".into(),
                data_type: PinType::Number,
                default: AuthorValue::Number(0.),
            }],
        });
        for (name, kind, purity) in [
            ("sync", InterfaceKind::Function, FunctionPurity::Impure),
            ("pure", InterfaceKind::Function, FunctionPurity::Pure),
            ("async", InterfaceKind::Task, FunctionPurity::Impure),
        ] {
            definition.interfaces.push(InterfaceDeclaration {
                id: ids.generate(),
                name: name.into(),
                kind,
                purity,
                visibility: InterfaceVisibility::Private,
                inputs: vec![],
                outputs: vec![],
                graph: None,
                variable: None,
                event: None,
            });
        }
        definition.variables.push(VariableDeclaration {
            id: ids.generate(),
            name: "instance".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(0.),
        });
        let context = DeclarationContext {
            project: ids.generate(),
            asset: ids.generate(),
            definition: definition.id,
            graph: Some(graph),
            project_revision: cell_project::ProjectRevision::new(0),
            document_revision: 0,
        };
        let rows = member_roots(context, &definition);
        let icon = |row: &TreeNode| match &row.icon {
            Some(TreeNodeIcon::Ref(icon)) => icon.clone(),
            _ => panic!("expected stable icon ref for {}", row.label),
        };
        for (label, expected) in [
            ("sync", icons::FUNCTION),
            ("pure", icons::FUNCTION_PURE),
            ("async", icons::FUNCTION_ASYNC),
            ("instance", icons::INSTANCE_VARIABLE),
            ("local", icons::VARIABLE),
        ] {
            let row = rows
                .iter()
                .flat_map(|root| &root.children)
                .find(|row| row.label == label)
                .unwrap();
            assert_eq!(icon(row), expected, "declaration {label}");
        }
        let cases = [
            (NodeTemplate::HostTask, icons::FUNCTION_ASYNC),
            (NodeTemplate::CallTask, icons::FUNCTION_ASYNC),
            (NodeTemplate::GetVariable, icons::INSTANCE_VARIABLE),
            (NodeTemplate::SetVariable, icons::INSTANCE_VARIABLE),
            (NodeTemplate::GetLocal, icons::VARIABLE),
            (NodeTemplate::SetLocal, icons::VARIABLE),
            (NodeTemplate::Delay, icons::DELAY),
            (NodeTemplate::WaitEvent, icons::DELAY),
        ];
        let mut document = BlueprintEditor::new();
        for (index, (template, _)) in cases.iter().enumerate() {
            document.add_node(*template, math::Vec2::new(index as f32 * 100., 0.));
        }
        for (row, (_, expected)) in roots(&document).iter().zip(cases) {
            assert_eq!(icon(row), expected);
        }
    }
}
