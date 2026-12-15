//! 声明与读写节点之间的只读导航。只在用户发起定位时扫描已交付的图。
use super::*;
use crate::blueprint_actions::BlueprintEditContext;
use blueprint_editor::NodeId;

impl MemberKey {
    pub(super) fn from_property(graph: GraphId, property: &NodeProperty) -> Option<Self> {
        match *property {
            NodeProperty::Variable(Some(id)) => Some(Self::Instance(id)),
            NodeProperty::Local(Some(id)) => Some(Self::Local(graph, id)),
            _ => None,
        }
    }
}

impl MemberVariablesPanel {
    /// 独立挂载、没有配套画布的面板不显示跳转入口。
    pub fn enable_reference_navigation(&mut self) {
        self.reference_navigation = true;
    }

    pub fn reveal_declaration(
        &mut self,
        ui: &mut DeclarativeUi,
        context: BlueprintEditContext,
        node: NodeId,
    ) -> Result<(), String> {
        if self.dialog.is_some() || self.pending.is_some() {
            return Err("请先完成当前变量编辑".into());
        }
        let author = self
            .author
            .as_ref()
            .filter(|a| a.context.graph_context() == Some(context))
            .ok_or("变量声明来源已变化")?;
        let GraphTarget::Definition { graph, .. } = context.graph;
        let key = author
            .definition
            .graph(graph)
            .and_then(|data| data.nodes.iter().find(|n| n.id == node))
            .and_then(|n| MemberKey::from_property(graph, &n.property))
            .filter(|key| key.name(&author.definition, author.context).is_some())
            .ok_or("当前节点没有可定位的变量声明")?;
        let row = key.row(author.context);
        let root = group_id(author.context);
        let parent = match key {
            MemberKey::Instance(_) => root,
            MemberKey::Local(graph, _) => {
                TreeGridRowId::new_v5(&root, graph.to_string().as_bytes())
            }
        };
        if !self.visible.contains_key(&row) {
            self.clear_search(ui);
            self.refresh_rows(ui)?;
        }
        let grid = self.id("member-grid");
        let revealed = ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(grid, |widget| {
                let grid = widget.as_any_mut().downcast_mut::<TreeGrid>().unwrap();
                grid.set_expanded(parent, true);
                grid.set_selected(Some(row));
                grid.selected() == Some(row)
            });
        if revealed != Some(true) {
            return Err("无法显示当前变量声明".into());
        }
        self.selected = Some(key);
        self.sync(ui);
        Ok(())
    }

    /// 从当前选中节点继续，按图内顺序循环。结果包括节点、序号和总数。
    pub fn next_reference(
        &self,
        context: BlueprintEditContext,
        selected: Option<NodeId>,
    ) -> Option<(NodeId, usize, usize)> {
        let author = self
            .author
            .as_ref()
            .filter(|a| a.context.graph_context() == Some(context))?;
        let key = self.selected?;
        let GraphTarget::Definition { graph, .. } = context.graph;
        let mut count = 0;
        let mut first = None;
        let mut next = None;
        let mut after_selection = false;
        for node in &author.definition.graph(graph)?.nodes {
            if MemberKey::from_property(graph, &node.property) != Some(key) {
                continue;
            }
            count += 1;
            first.get_or_insert((node.id, count));
            if after_selection {
                next = Some((node.id, count));
            }
            after_selection = Some(node.id) == selected;
        }
        let (node, index) = next.or(first)?;
        Some((node, index, count))
    }
}
