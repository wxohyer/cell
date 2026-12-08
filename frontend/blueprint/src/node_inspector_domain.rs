//! 从已交付的作者投影提取选中节点变更。游标随作者交付更新，独立于重绘、缩放、指针和暂态提示。
use super::{
    BlueprintEditContext, BlueprintEditor, BlueprintNode, BlueprintViews, Field,
    InspectorEditability, NodeId, State,
};
use blueprint_editor::inspector_schema::{self, FieldSpec};
use blueprint_editor::{BlueprintInputEvent, BlueprintInputPhase, GraphTarget, NodeTemplate};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NodeInspectorChange {
    Context,
    Fields(Vec<Field>),
    Structure,
}

impl NodeInspectorChange {
    fn fields(fields: Vec<Field>) -> Self {
        if fields.is_empty() {
            Self::Context
        } else {
            Self::Fields(fields)
        }
    }
}

#[derive(Clone)]
pub(crate) struct NodeInspectorCursor {
    owner: Weak<RefCell<State>>,
    context: BlueprintEditContext,
    node: NodeId,
    view: u64,
    metadata: u64,
    projection: u64,
    key_event: Option<BlueprintInputEvent>,
}

/// 独立于字段结构的选择、命令准入和待确认反馈。写入需要原编辑租约。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NodeInspectorFrame {
    pub context: BlueprintEditContext,
    pub node: NodeId,
    pub type_title: &'static str,
    pub editability: InspectorEditability,
    pub pending: Option<(Field, String)>,
}

#[derive(Default)]
pub(super) struct NodeInspectorProjection {
    /// 值更新或普通拖动可复用下标。结构修改可能改变节点顺序，复用时先核对 ID。
    slot: Cell<Option<usize>>,
    generation: u64,
    last: Option<(NodeId, NodeInspectorChange)>,
}

impl NodeInspectorProjection {
    fn find<'a>(&self, document: &'a BlueprintEditor, id: NodeId) -> Option<&'a BlueprintNode> {
        if let Some(node) = self.slot.get().and_then(|i| document.nodes.get(i))
            && node.id == id
        {
            return Some(node);
        }
        let slot = document.nodes.iter().position(|node| node.id == id);
        self.slot.set(slot);
        slot.and_then(|index| document.nodes.get(index))
    }

    fn advance(&mut self, id: Option<NodeId>, change: NodeInspectorChange) {
        self.generation = self
            .generation
            .checked_add(1)
            .expect("node projection generation exhausted");
        self.last = id.map(|id| (id, change));
    }

    fn compare(
        &self,
        id: Option<NodeId>,
        before: Option<&BlueprintEditor>,
        after: Option<&BlueprintEditor>,
    ) -> NodeInspectorChange {
        let effects = id.and_then(|id| {
            let before = self.find(before?, id)?;
            let after = self.find(after?, id)?;
            inspector_schema::value_effects(before, after)
        });
        effects.map_or(NodeInspectorChange::Structure, NodeInspectorChange::fields)
    }

    pub(super) fn accept_content(
        &mut self,
        selected: Option<NodeId>,
        before: &BlueprintEditor,
        after: &BlueprintEditor,
    ) {
        let change = self.compare(selected, Some(before), Some(after));
        self.advance(selected, change);
    }

    pub(super) fn accept_geometry(
        &mut self,
        selected: Option<NodeId>,
        receipt: &crate::geometry_receipt::BlueprintGeometryReceipt,
    ) {
        let change = selected
            .and_then(|id| receipt.nodes.iter().find(|patch| patch.id == id))
            .map_or(NodeInspectorChange::Context, |patch| {
                let mut affected = Vec::new();
                if patch.before_position.x.to_bits() != patch.after_position.x.to_bits() {
                    affected.push(Field::X);
                }
                if patch.before_position.y.to_bits() != patch.after_position.y.to_bits() {
                    affected.push(Field::Y);
                }
                if patch.before_size.x.to_bits() != patch.after_size.x.to_bits() {
                    affected.push(Field::Width);
                }
                if patch.before_size.y.to_bits() != patch.after_size.y.to_bits() {
                    affected.push(Field::Height);
                }
                NodeInspectorChange::fields(affected)
            });
        self.advance(selected, change);
    }
}

impl State {
    fn inspector_key_event(&self, node: &BlueprintNode) -> Option<BlueprintInputEvent> {
        if node.template != NodeTemplate::BeginPlay {
            return None;
        }
        let metadata = self.qualified_inspector_metadata()?;
        let GraphTarget::Definition { graph, .. } = metadata.context.graph;
        let mut handlers = metadata
            .definition
            .handlers
            .iter()
            .filter(|handler| handler.graph == graph && handler.entry == node.id);
        let handler = handlers.next()?;
        if handlers.next().is_some() {
            return None;
        }
        let event = metadata
            .definition
            .events
            .iter()
            .find(|event| event.id == handler.event)?;
        BlueprintInputEvent::from_declarations(handler, event)
    }

    pub(super) fn note_inspector_document_change(
        &mut self,
        next: Option<&BlueprintEditor>,
        selected: Option<NodeId>,
    ) {
        let change = self
            .node_inspector
            .compare(selected, self.document.as_deref(), next);
        self.node_inspector.advance(selected, change);
    }

    fn qualified_inspector_target(&self) -> Option<(BlueprintEditContext, &BlueprintNode)> {
        let context = self.context?;
        if self.presentation_suspended
            || self.presentation_invalid
            || self.author_context != Some(context)
        {
            return None;
        }
        let node = self
            .node_inspector
            .find(self.document.as_deref()?, self.selected?)?;
        Some((context, node))
    }
}

impl BlueprintViews {
    pub(crate) fn node_inspector_frame(&self) -> Option<NodeInspectorFrame> {
        let state = self.state.borrow();
        let (context, node) = state.qualified_inspector_target()?;
        Some(NodeInspectorFrame {
            context,
            node: node.id,
            type_title: match state.inspector_key_event(node).map(|event| event.phase) {
                Some(BlueprintInputPhase::Pressed) => "按键事件 · 按下",
                Some(BlueprintInputPhase::Released) => "按键事件 · 释放",
                None => node.template.title(),
            },
            editability: state.inspector_editability(context, node.id),
            pending: state
                .pending_field
                .as_ref()
                .filter(|pending| pending.lease.node == node.id)
                .map(|pending| (pending.lease.field, pending.value.clone())),
        })
    }

    pub(crate) fn node_inspector_change(
        &self,
        previous: Option<&NodeInspectorCursor>,
    ) -> Option<(NodeInspectorCursor, NodeInspectorChange)> {
        let state = self.state.borrow();
        let (context, node) = state.qualified_inspector_target()?;
        let cursor = NodeInspectorCursor {
            owner: Rc::downgrade(&self.state),
            node: node.id,
            context,
            view: state.field_view_generation,
            projection: state.node_inspector.generation,
            metadata: state.inspector_metadata_epoch,
            key_event: state.inspector_key_event(node),
        };
        let previous = previous.filter(|old| {
            old.owner.ptr_eq(&cursor.owner)
                && old.node == cursor.node
                && old.view == cursor.view
                && old.context.same_graph(context)
                && old.key_event == cursor.key_event
                && (old.metadata == cursor.metadata
                    || old.key_event.is_none() && !node.template.requires_definition_context())
        });
        let change = match previous {
            Some(old) if old.projection == cursor.projection => NodeInspectorChange::Context,
            Some(old) if old.projection.checked_add(1) == Some(cursor.projection) => state
                .node_inspector
                .last
                .as_ref()
                .filter(|(id, _)| *id == node.id)
                .map(|(_, change)| change.clone())
                .unwrap_or(NodeInspectorChange::Structure),
            _ => NodeInspectorChange::Structure,
        };
        Some((cursor, change))
    }

    pub(crate) fn node_inspector_field(&self, field: Field) -> Option<FieldSpec> {
        let state = self.state.borrow();
        let (_, node) = state.qualified_inspector_target()?;
        // 内置和 SDK 节点共享基本字段，直接读取可避免枚举声明、选项、宿主操作和其它 SDK 输入。
        if field.is_geometry() || matches!(field, Field::Title | Field::Enabled) {
            return inspector_schema::field(node, field);
        }
        state.inspector_field(node, field)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::NodeTemplate;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use math::Vec2;
    use std::sync::Arc;

    #[test]
    fn full_author_delivery_tracks_only_selected_axes_and_guards_row_leases() {
        let mut graph = BlueprintEditor::new();
        let other = graph.add_node(NodeTemplate::Integer, Vec2::new(0., 0.));
        let selected = graph.add_node(NodeTemplate::Float, Vec2::new(10., 20.));
        let mut ids = SequenceIdGenerator::new(938_410_000);
        let mut ctx = BlueprintEditContext {
            graph: crate::test_support::current_graph(&graph),
            project: ids.generate(),
            asset: ids.generate(),
            document_revision: 1,
            project_revision: cell_project::ProjectRevision::new(1),
        };
        let views = BlueprintViews::default();
        let install = |ctx, graph: &BlueprintEditor| {
            views.set_edit_context(Some(ctx), false, false);
            views.sync_author_snapshot(Arc::new(graph.clone()), ctx, Some(selected), String::new());
        };
        install(ctx, &graph);
        let (start, change) = views.node_inspector_change(None).unwrap();
        assert_eq!(change, NodeInspectorChange::Structure);
        ctx.document_revision += 1;
        graph.node_mut(other).unwrap().position.y = 30.;
        install(ctx, &graph);
        let (after_other, change) = views.node_inspector_change(Some(&start)).unwrap();
        assert_eq!(change, NodeInspectorChange::Context);
        ctx.document_revision += 1;
        graph.node_mut(selected).unwrap().position.x = 11.;
        install(ctx, &graph);
        let (after_x, change) = views.node_inspector_change(Some(&after_other)).unwrap();
        assert_eq!(change, NodeInspectorChange::Fields(vec![Field::X]));
        assert_eq!(views.node_inspector_field(Field::X).unwrap().value, "11");
        assert_eq!(views.node_inspector_frame().unwrap().context, ctx);
        assert_eq!(
            views.node_inspector_change(Some(&start)).unwrap().1,
            NodeInspectorChange::Structure
        );
        views.set_selections(&[other], Some(other));
        views.set_selections(&[selected], Some(selected));
        assert_eq!(
            views.node_inspector_change(Some(&after_x)).unwrap().1,
            NodeInspectorChange::Structure
        );
    }
}
