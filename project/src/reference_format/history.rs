//! Projection follows the owning db history graph. Weak node identity and weak
//! entry identity are separate, process-local cache keys, never disk authority.
use super::*;
use crate::ProjectChangeSet;
use db::{
    OperationHistory,
    operation_history::{HistoryNodeParts, HistoryNodeView, WeakHistoryNode},
};
use std::collections::HashMap;
use std::sync::Arc;

mod stepper;
pub(crate) use stepper::HistoryProjectionStepper;

#[derive(Clone, Debug)]
pub(crate) struct StoredEntry {
    pub reference: ObjectRef,
    pub effect: Effect,
    pub request: ObjectRef,
}
#[derive(Clone, Default)]
pub(crate) struct HistoryProjection {
    nodes: Arc<std::sync::Mutex<HashMap<WeakHistoryNode<ProjectChangeSet>, ObjectRef>>>,
}
impl HistoryProjection {
    pub(crate) fn project(
        &self,
        history: &OperationHistory<ProjectChangeSet>,
        project: db::ProjectId,
        publication_context: ObjectRef,
        objects: &mut ObjectBatch,
        b: &mut Budget,
    ) -> Result<ObjectRef> {
        require(
            history.undo_len() + history.redo_len() <= HISTORY_COUNT as usize,
            "combined history count",
        )?;
        let (undo, redo) = history.root_views();
        let mut nodes = self
            .nodes
            .lock()
            .map_err(|_| invalid("history projection cache poisoned"))?;
        fn walk(
            durable: &HashMap<WeakHistoryNode<ProjectChangeSet>, ObjectRef>,
            local: &mut HashMap<WeakHistoryNode<ProjectChangeSet>, ObjectRef>,
            confirmations: &Arc<
                std::sync::Mutex<HashMap<WeakHistoryNode<ProjectChangeSet>, ObjectRef>>,
            >,
            n: HistoryNodeView<'_, ProjectChangeSet>,
            project: db::ProjectId,
            objects: &mut ObjectBatch,
            b: &mut Budget,
        ) -> Result<ObjectRef> {
            b.visit()?;
            let key = n.weak_key();
            if let Some(r) = durable.get(&key).or_else(|| local.get(&key)) {
                r.check(project, Role::HistoryNode)?;
                return Ok(r.clone());
            }
            require(
                durable.len() + local.len() < 16_384,
                "history cache full / NeedsCold",
            )?;
            let node = match n.parts() {
                HistoryNodeParts::Leaf { operation, .. } => {
                    let entry = operation
                        .reference_entry()
                        .ok_or_else(|| invalid("unproven/mixed history entry"))?;
                    entry.reference.check(project, Role::HistoryEntry)?;
                    HistoryNode::Leaf {
                        entry: entry.reference.clone(),
                    }
                }
                HistoryNodeParts::Branch { left, right } => HistoryNode::Branch {
                    left: walk(durable, local, confirmations, left, project, objects, b)?,
                    right: walk(durable, local, confirmations, right, project, objects, b)?,
                    count: u64::try_from(n.count()).map_err(|_| budget("history count"))?,
                    charge: u64::try_from(n.charge()).map_err(|_| budget("history charge"))?,
                    height: n.height(),
                },
            };
            let r = objects.put(project, Role::HistoryNode, &node, b)?;
            objects.ledger_history_node(&r, &node);
            local.insert(key.clone(), r.clone());
            objects
                .history_nodes
                .push((confirmations.clone(), key, r.clone()));
            Ok(r)
        }
        let mut local = HashMap::new();
        let charged = undo.map_or(0, |n| n.charge()) + redo.map_or(0, |n| n.charge());
        require(charged <= HISTORY_BYTES as u128, "combined history charge")?;
        let root = HistoryRoot {
            undo: undo
                .map(|n| walk(&nodes, &mut local, &self.nodes, n, project, objects, b))
                .transpose()?,
            redo: redo
                .map(|n| walk(&nodes, &mut local, &self.nodes, n, project, objects, b))
                .transpose()?,
            undo_count: history.undo_len() as u64,
            redo_count: history.redo_len() as u64,
            charged_bytes: charged as u64,
            publication_context,
        };
        let reference = objects.put(project, Role::HistoryRoot, &root, b)?;
        objects.ledger_history_root(&reference, &root);
        Ok(reference)
    }
}

impl HistoryProjection {
    /// Only called after cold semantic loader verified every stored child and
    /// recomputed an exactly identical source root, never after shape-only decode.
    pub(super) fn confirm_verified_graph(&self, objects: &ObjectBatch) -> Result<()> {
        let mut nodes = self
            .nodes
            .lock()
            .map_err(|_| invalid("history cache poisoned"))?;
        for (_, key, reference) in &objects.history_nodes {
            nodes.insert(key.clone(), reference.clone());
        }
        Ok(())
    }
}
