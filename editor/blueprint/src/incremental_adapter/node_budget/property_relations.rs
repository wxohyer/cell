//! Existing outgoing relations retained by signature-changing Pin rows.
//! Counts come from current wire roots and prepaid payload arrays, never Pin
//! after-images. Relation equality/diff membership can be quadratic.
use super::*;
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("property relation fee overflow"))
}
fn text(n: u64) -> Result<u64, ProjectCommandError> {
    sum(&[mul(n, 2)?, 32])
}
fn relation() -> Result<u64, ProjectCommandError> {
    let reference = sum(&[
        text("blueprint.pin".len() as u64)?,
        text("document_path".len() as u64)?,
        text(36)?,
        text(207)?,
    ])?;
    sum(&[
        4 * size_of::<cell_semantics::SemanticRelation>() as u64 + 128,
        text("blueprint.connected_to".len() as u64)?,
        mul(2, reference)?,
    ])
}
pub(super) fn edges(
    state: &Working,
    delta: Option<&serde_json::Value>,
) -> Result<u64, ProjectCommandError> {
    let current = state.wires.as_ref().map_or(0, |w| w.edge_count()) as u64;
    let Some(delta) = delta else {
        return Ok(current);
    };
    let patch = &delta["property_topology"];
    let payload = ["before", "after"]
        .into_iter()
        .map(|side| property_scope_budget::graph_connections(&patch[side]["data"]).len())
        .max()
        .unwrap_or(0) as u64;
    // A forged before-image can replace the target graph. Existing other graphs
    // remain, so the sum bounds the entire replay even when graph fee parsing
    // cannot recover a canonical target from hostile input.
    let target = delta["graph"]["identity"]["path"]
        .as_str()
        .and_then(cost_graph)
        .filter(|id| state.node_tables.get(id).is_some());
    let old = target
        .and_then(|id| state.wires.as_ref().map(|w| w.graph(id).edges.len() as u64))
        .unwrap_or(0);
    current
        .checked_sub(old)
        .and_then(|n| n.checked_add(payload))
        .ok_or_else(|| invalid("property relation count overflow"))
}
pub(super) fn upper(
    edges: u64,
    passes: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    let row = relation()?;
    let n = edges;
    let levels = u64::from(u64::BITS - n.max(2).leading_zeros());
    let comparisons = sum(&[
        mul(12, sum(&[mul(n, n)?, mul(3, n)?])?)?, // six diffs/apply, two contains scans each
        mul(12, n)?,                               // six complete relation-Vec equality scans
        mul(18, sum(&[mul(4, mul(mul(2, n)?, levels)?)?, mul(2, n)?])?)?, // canonical sorts
    ])?;
    let work = mul(passes, mul(sum(&[mul(18, n)?, comparisons])?, row)?)?;
    // Deep final Program diff holds 14 copies. A separate whole relation Vec
    // covers stable-sort scratch without borrowing any returned receipt credit.
    Ok(cell_project::ProjectDomainTypedActionUpperBound {
        work_units: work,
        staged_bytes: mul(mul(15, n)?, row)?,
        resident_bytes: mul(mul(4, n)?, row)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn real_connected_relation_codec_and_path_fit_layout() {
        let mut ids = SequenceIdGenerator::new(930_000_000);
        let owner = ids.generate::<db::AssetId>().into_raw();
        let graph = GraphTarget::Definition {
            definition: ids.generate(),
            graph: ids.generate(),
        };
        let source = pin_semantic_ref(owner, graph, ids.generate(), ids.generate());
        let actual = crate::semantics::connected_pin_relation(
            owner,
            graph,
            &source,
            ids.generate(),
            ids.generate(),
        );
        assert_eq!(actual.kind.as_str(), "blueprint.connected_to");
        for r in [&actual.source, &actual.target] {
            let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &r.identity else {
                panic!("document path required")
            };
            assert!(path.as_str().len() <= 207);
        }
        let bound = relation().unwrap();
        assert!(native(&actual, false).unwrap() <= bound);
        assert!(compact_count(&actual).unwrap() <= bound);
        assert_eq!(upper(0, 2).unwrap().work_units, 0);
    }
}
