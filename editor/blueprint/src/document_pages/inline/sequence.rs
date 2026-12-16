//! One page edit for a confirmed graph command. A step may depend on an
//! earlier node birth, Pin shape or wire anchor, so its inverse must run
//! before all preceding inverses. Only the final roots reach the page writer.
use super::*;
use crate::{BlueprintDefinitionWitnessShape as Shape, behavior::graph_actions};
use cell_semantics::SemanticDiff;

impl BlueprintWorkingDefinition {
    pub(crate) fn prepare_inline_sequence(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
    ) -> Result<Option<(ProjectDomainDeltaResult, Self)>> {
        let mut diff = SemanticDiff::default();
        let mut reverse_diff = SemanticDiff::default();
        // Bound the accumulated child receipts as they arrive, including
        // edits of the same record that might cancel later in the sequence.
        let mut delta_bytes = 0u64;
        let mut diff_bytes = 0u64;
        let Some((delta, next)) = graph_actions::prepare_graph_only(
            self,
            revision,
            request,
            context,
            |delta, forward, inverse| {
                delta_bytes += Shape::from_value(delta)?.compact_bytes;
                diff_bytes += Shape::from_value(&forward)?.compact_bytes
                    + Shape::from_value(&inverse)?.compact_bytes;
                if delta_bytes > 4 << 20 || diff_bytes > 8 << 20 {
                    return Err(budget("inline graph sequence exceeds receipt budget"));
                }
                diff.changes.extend(forward.changes);
                reverse_diff
                    .changes
                    .extend(inverse.changes.into_iter().rev());
                Ok(())
            },
        )?
        else {
            return Ok(None);
        };
        reverse_diff.changes.reverse();
        // A batch can undo its own changes. Compare only the authoritative
        // touched rows, including wire order and exact signed numeric values.
        if self.record_changes(&next, &delta)?.is_empty() {
            return Ok(Some((
                ProjectDomainDeltaResult {
                    delta: serde_json::Value::Null,
                    diff: SemanticDiff::default(),
                    reverse_diff: SemanticDiff::default(),
                },
                self.clone(),
            )));
        }
        if diff.changes.is_empty() || reverse_diff.changes.is_empty() {
            return Err(invalid("missing inline graph sequence Diff"));
        }
        Ok(Some((
            ProjectDomainDeltaResult {
                delta,
                diff,
                reverse_diff,
            },
            next,
        )))
    }
}
