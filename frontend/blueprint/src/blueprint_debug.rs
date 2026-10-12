//! Read-only debugger projection and personal breakpoint intents.
//! Node IDs are canonical author IDs, never VM node keys or presentation IDs.
use blueprint_editor::{DefinitionId, GraphId, NodeId};
use db::{AssetId, ProjectId};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Host-authorized source lease, independent of author editing permissions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintDebugContext {
    pub project: ProjectId,
    pub asset: AssetId,
    pub definition: DefinitionId,
    pub graph: GraphId,
    pub session_generation: u64,
    /// Personal configuration generation, not an author revision.
    pub config_generation: u64,
    /// Exact frozen source when available; never inferred from the edit context.
    pub source: Option<blueprint::DefinitionSourceKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintBreakpointMarker {
    pub node: NodeId,
    /// False for a pause cursor with no personal breakpoint configuration.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintDebugRequest {
    pub context: BlueprintDebugContext,
    pub node: NodeId,
    pub action: BlueprintDebugAction,
}

/// Cached IDs and markers only. The host owns configuration and execution.
#[derive(Default)]
pub(crate) struct DebugProjection {
    pub context: Option<BlueprintDebugContext>,
    pub nodes: BTreeSet<NodeId>,
    pub markers: BTreeMap<NodeId, BlueprintBreakpointMarker>,
    pub epoch: u64,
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
        self.context = context;
        self.markers.clear();
        self.requests.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub fn sync_nodes(&mut self, nodes: impl IntoIterator<Item = NodeId>) {
        self.nodes = nodes.into_iter().collect();
        self.markers.retain(|node, _| self.nodes.contains(node));
        // A new document projection retires menus and unconsumed requests even
        // if it happens to reuse the same node set.
        self.requests.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub fn set_markers(&mut self, markers: Vec<BlueprintBreakpointMarker>) {
        let markers = markers
            .into_iter()
            .filter(|marker| self.context.is_some() && self.nodes.contains(&marker.node))
            .map(|marker| (marker.node, marker))
            .collect();
        if self.markers != markers {
            self.markers = markers;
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
