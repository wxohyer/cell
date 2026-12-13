//! 只读调试投影与个人断点意图。节点使用正式作者 ID，不使用 VM 节点键或展示 ID。
use blueprint_editor::{DefinitionId, GraphId, NodeId};
use db::{AssetId, ProjectId};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Host 授权的来源租约，独立于作者编辑权限。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintDebugContext {
    pub project: ProjectId,
    pub asset: AssetId,
    pub definition: DefinitionId,
    pub graph: GraphId,
    pub session_generation: u64,
    /// 个人配置代际，不是作者修订号。
    pub config_generation: u64,
    /// 可用时携带精确冻结来源，不从编辑上下文推断。
    pub source: Option<blueprint::DefinitionSourceKey>,
}

/// Host 提供的单节点断点与暂停光标展示状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintBreakpointMarker {
    pub node: NodeId,
    /// 只有暂停光标、没有个人断点配置时为 false。
    pub configured: bool,
    pub enabled: bool,
    pub bound: bool,
    pub current: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlueprintDebugAction {
    Toggle,
    SetEnabled(bool),
    Remove,
}

/// 绑定原调试来源与作者节点的个人断点操作请求，由 Host 校验执行。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintDebugRequest {
    pub context: BlueprintDebugContext,
    pub node: NodeId,
    pub action: BlueprintDebugAction,
}

/// 仅缓存 ID 和标记；配置与执行由 Host 持有。
#[derive(Default)]
pub(crate) struct DebugProjection {
    pub context: Option<BlueprintDebugContext>,
    pub nodes: BTreeSet<NodeId>,
    pub markers: BTreeMap<NodeId, BlueprintBreakpointMarker>,
    pub last_executed: Option<NodeId>,
    pub epoch: u64,
    pub transition_seq: u64,
    pub transitions: VecDeque<(u64, NodeId, NodeId)>,
    last_transition_node: Option<NodeId>,
    requests: VecDeque<BlueprintDebugRequest>,
}

impl DebugProjection {
    pub fn set_context(&mut self, context: Option<BlueprintDebugContext>) {
        let context = context.filter(|context| {
            context
                .source
                .is_none_or(|source| source.definition == context.definition)
        });
        if self.context == context {
            return;
        }
        // 单独修改个人断点配置不改变运行来源。换图或撤销授权后不能沿用旧光标。
        if !self.context.zip(context).is_some_and(|(mut old, next)| {
            old.config_generation = next.config_generation;
            old == next
        }) {
            self.last_executed = None;
        }
        self.context = context;
        self.markers.clear();
        self.transitions.clear();
        self.last_transition_node = None;
        self.requests.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub fn sync_nodes(&mut self, nodes: impl IntoIterator<Item = NodeId>) {
        self.nodes = nodes.into_iter().collect();
        self.markers.retain(|node, _| self.nodes.contains(node));
        self.last_executed = self.last_executed.filter(|node| self.nodes.contains(node));
        // 即使节点 ID 不变，新文档中的连接也可能已被替换。
        self.last_transition_node = None;
        self.transitions.clear();
        // 新文档投影会退役菜单及未消费请求，即使节点集合恰好相同。
        self.requests.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    fn record_transition(&mut self, next: NodeId) {
        if let Some(prev) = self.last_transition_node
            && prev != next
        {
            self.transition_seq = self.transition_seq.wrapping_add(1);
            if self.transitions.len() >= 16 {
                self.transitions.pop_front();
            }
            self.transitions
                .push_back((self.transition_seq, prev, next));
        }
        self.last_transition_node = Some(next);
    }

    pub fn set_last_executed(&mut self, node: Option<NodeId>) {
        let node = node.filter(|node| self.nodes.contains(node));
        if self.last_executed != node {
            self.last_executed = node;
            if let Some(next) = node {
                self.record_transition(next);
            } else if !self.markers.values().any(|m| m.current) {
                self.last_transition_node = None;
                self.transitions.clear();
            }
            self.epoch = self.epoch.wrapping_add(1);
        }
    }

    pub fn set_markers(&mut self, markers: Vec<BlueprintBreakpointMarker>) {
        let markers: BTreeMap<NodeId, BlueprintBreakpointMarker> = markers
            .into_iter()
            .filter(|marker| self.context.is_some() && self.nodes.contains(&marker.node))
            .map(|marker| (marker.node, marker))
            .collect();
        if self.markers != markers {
            let next_current = markers.values().find(|m| m.current).map(|m| m.node);
            self.markers = markers;
            if let Some(curr) = next_current {
                self.record_transition(curr);
            } else if self.last_executed.is_none() {
                self.last_transition_node = None;
                self.transitions.clear();
            }
            self.epoch = self.epoch.wrapping_add(1);
        }
    }

    pub fn accepts(&self, context: BlueprintDebugContext, node: NodeId) -> bool {
        self.context == Some(context) && self.nodes.contains(&node)
    }

    pub fn enqueue(&mut self, request: BlueprintDebugRequest) -> bool {
        if !self.accepts(request.context, request.node) || self.requests.len() >= 64 {
            return false;
        }
        self.requests.push_back(request);
        true
    }

    pub fn take_request(&mut self) -> Option<BlueprintDebugRequest> {
        while let Some(request) = self.requests.pop_front() {
            if self.accepts(request.context, request.node) {
                return Some(request);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    fn context() -> BlueprintDebugContext {
        BlueprintDebugContext {
            project: SystemIdGenerator.generate(),
            asset: SystemIdGenerator.generate(),
            definition: SystemIdGenerator.generate(),
            graph: SystemIdGenerator.generate(),
            session_generation: 1,
            config_generation: 1,
            source: None,
        }
    }

    #[test]
    fn changing_debug_source_cannot_replay_an_old_edge_between_reused_node_ids() {
        let a = SystemIdGenerator.generate();
        let b = SystemIdGenerator.generate();
        let mut projection = DebugProjection::default();
        let mut context = context();
        projection.sync_nodes([a, b]);
        projection.set_context(Some(context));
        projection.set_last_executed(Some(a));
        projection.set_last_executed(Some(b));
        assert_eq!(projection.transitions.len(), 1);

        context.session_generation += 1;
        projection.set_context(Some(context));
        assert_eq!(projection.last_executed, None);
        projection.set_last_executed(Some(a));
        assert!(projection.transitions.is_empty());

        projection.set_last_executed(Some(b));
        assert_eq!(projection.transitions.len(), 1);
        projection.sync_nodes([a, b]);
        projection.set_last_executed(Some(a));
        assert!(projection.transitions.is_empty());
    }

    #[test]
    fn configuration_and_session_changes_retire_requests() {
        let node = SystemIdGenerator.generate();
        let mut projection = DebugProjection::default();
        projection.sync_nodes([node]);
        let mut context = context();
        projection.set_context(Some(context));
        for session_change in [false, true] {
            let request = BlueprintDebugRequest {
                context,
                node,
                action: BlueprintDebugAction::Toggle,
            };
            assert!(projection.enqueue(request));
            if session_change {
                context.session_generation += 1;
            } else {
                context.config_generation += 1;
            }
            projection.set_context(Some(context));
            assert!(projection.take_request().is_none());
            assert!(!projection.enqueue(request));
        }
    }

    #[test]
    fn markers_are_canonical_and_identical_projection_does_not_redraw() {
        let node = SystemIdGenerator.generate();
        let unknown = SystemIdGenerator.generate();
        let mut projection = DebugProjection::default();
        projection.sync_nodes([node]);
        projection.set_context(Some(context()));
        let marker = BlueprintBreakpointMarker {
            node,
            configured: true,
            enabled: true,
            bound: false,
            current: false,
        };
        projection.set_markers(vec![
            marker,
            BlueprintBreakpointMarker {
                node: unknown,
                ..marker
            },
        ]);
        assert_eq!(projection.markers.len(), 1);
        let epoch = projection.epoch;
        projection.set_markers(vec![marker, marker]);
        assert_eq!(projection.epoch, epoch);
        projection.sync_nodes([]);
        assert!(projection.markers.is_empty());
        assert!(!projection.enqueue(BlueprintDebugRequest {
            context: projection.context.unwrap(),
            node,
            action: BlueprintDebugAction::Remove,
        }));
    }
}
