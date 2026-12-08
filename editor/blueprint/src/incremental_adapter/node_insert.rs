//! 蓝图增量适配器节点插入门面：定义节点索引与记录度量类型，并拆分索引构建、索引变更、工作态插入与单元测试子模块。

//! Standalone current-protocol node insertion. Only stable identities enter wire;
//! current order is the stable NodeId link root, including after canonical reopen.
use super::ordered_members::MemberStatus;
use super::*;

#[derive(Clone)]
struct IdentitySlot<T> {
    owner: T,
    live: bool,
}
#[derive(Clone)]
struct PinIdentitySlot {
    owner: NodeKey,
    live: bool,
    index: usize,
}
const _: () = {
    assert!(std::mem::size_of::<PinIdentitySlot>() >= std::mem::size_of::<IdentitySlot<NodeKey>>());
};
/// Extra shallow Pin-value bytes relative to the pre-B2 owner/live inventory.
/// Used explicitly in cold allocation preflight; actual map owner queries use
/// PinIdentitySlot directly on every real Pin mutation.
pub(super) fn pin_position_slot_growth() -> u64 {
    (std::mem::size_of::<PinIdentitySlot>() - std::mem::size_of::<IdentitySlot<NodeKey>>()) as u64
}
type ParameterConsumers = PersistentAuthorMap<NodeId, ()>;
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ParameterConsumerSummary {
    pub(super) count: u64,
    pub(super) height: usize,
    pub(super) lookup_work: u64,
}
/// One current reference-role consumer can own at most one outer port row and
/// one nested NodeId entry. Cold callers multiply actual source NodeData count.
pub(super) fn parameter_consumer_entry_upper() -> Result<u64, ProjectCommandError> {
    node_budget::sum(&[
        node_budget::map::<(GraphId, crate::PortId), ParameterConsumers>(1)?,
        node_budget::map::<NodeId, ()>(1)?,
    ])
}
pub(super) fn parameter_consumer_cold_paths_upper(
    nodes: usize,
) -> Result<blueprint_definition::author_collections::CollectionAllocationUpper, ProjectCommandError>
{
    wire_state::map_operations_at::<(GraphId, crate::PortId), ParameterConsumers>(
        0, 0, nodes, 0, 0,
    )?
    .checked_add(wire_state::map_operations_at::<NodeId, ()>(
        0, 0, nodes, 0, 0,
    )?)
    .map_err(|_| invalid("cold parameter consumer COW upper overflow"))
}
fn parameter_reference_role(node: &NodeData) -> Option<crate::PortId> {
    match &node.property {
        NodeProperty::Parameter(Some(port)) => Some(*port),
        _ => None,
    }
}
/// 当前NodeData的派生数字；不包含presentation或任何业务节点名称。
/// cold与所有record替换共用payload入口，Move可复用同一正文metrics。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NodeRecordMetrics {
    pub(super) native: u32,
    pub(super) compact_bytes: std::num::NonZeroU32,
    pub(super) projection: NodeBodyProjection,
    pin_id_bytes: u32,
    pin_label_bytes: u32,
    static_declaration_bytes: u32,
}
/// Actual semantic body only. Geometry always comes from the current image.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct NodeBodyProjection {
    pub(super) body_native: u32,
    pub(super) body_compact: u32,
    pub(super) geometry_native: u32,
    pub(super) label_compact: u32,
    pub(super) title_value_compact: u32,
    pub(super) enabled_value_compact: u32,
    pub(super) state_enabled_compact: u32,
    pub(super) row_work: u32,
    pub(super) row_temporary: u32,
    pub(super) eligibility_work: u32,
    pub(super) eligibility_temporary: u32,
}
impl NodeBodyProjection {
    pub(super) fn checked(
        m: crate::node_row_source::NodeRowMetrics,
    ) -> Result<Self, ProjectCommandError> {
        let n = |value| {
            u32::try_from(value).map_err(|_| invalid("node body metric exceeds document bound"))
        };
        Ok(Self {
            body_native: n(m.body_native_bytes)?,
            body_compact: n(m.body_compact_bytes)?,
            geometry_native: n(m
                .native_bytes
                .checked_sub(m.body_native_bytes)
                .ok_or_else(|| invalid("row geometry metric underflow"))?)?,
            label_compact: n(m.label_compact_bytes)?,
            title_value_compact: n(m.title_value_compact_bytes)?,
            enabled_value_compact: n(m.enabled_value_compact_bytes)?,
            state_enabled_compact: n(m.state_enabled_compact_bytes)?,
            row_work: n(m.work_units)?,
            row_temporary: n(m.temporary_bytes)?,
            eligibility_work: n(m.eligibility_work_units)?,
            eligibility_temporary: n(m.eligibility_temporary_bytes)?,
        })
    }
}
impl NodeRecordMetrics {
    fn checked(
        native: u64,
        compact_bytes: std::num::NonZeroU32,
    ) -> Result<Self, ProjectCommandError> {
        // The typed-root limit follows the shared Project Cold Resident cap.
        // Canonical bodies remain bounded at 32 MiB. Keep the checked u32 conversion.
        Ok(Self {
            native: u32::try_from(native).map_err(|_| {
                ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "node native fee exceeds representable root bound",
                )
            })?,
            compact_bytes,
            projection: NodeBodyProjection::default(),
            pin_id_bytes: 0,
            pin_label_bytes: 0,
            static_declaration_bytes: 0,
        })
    }
}

const _: () = {
    assert!(
        std::mem::size_of::<NodeRecordMetrics>()
            == 2 * std::mem::size_of::<u32>()
                + std::mem::size_of::<NodeBodyProjection>()
                + 3 * std::mem::size_of::<u32>()
    );
    assert!(std::mem::align_of::<NodeRecordMetrics>() <= std::mem::align_of::<u64>());
};
#[derive(Clone, Default)]
pub(super) struct NodeIndexes {
    pub(super) declaration_users: Option<Arc<super::definition_node_users::NodeUsers>>,
    nodes: PersistentAuthorMap<NodeId, IdentitySlot<GraphId>>,
    pins: PersistentAuthorMap<BlueprintPinId, PinIdentitySlot>,
    references: PersistentAuthorMap<NodeKey, usize>,
    parameter_consumers: PersistentAuthorMap<(GraphId, crate::PortId), ParameterConsumers>,
    parameter_consumers_nested_native: u64,
    max_parameter_consumer_height: usize,
    max_parameter_consumer_len: usize,
    function_graphs: PersistentAuthorMap<GraphId, bool>,
    presentations: PersistentAuthorMap<GraphId, usize>,
    insertions: PersistentAuthorMap<NodeKey, db::BlobId>,
    live_nodes: usize,
    live_pins: usize,
    pub(super) max_node_pins: usize,
    work: CollectionEditStats,
    payloads: PersistentAuthorMap<NodeKey, NodeRecordMetrics>,
    payload_native: u64,
    pin_id_bytes: u64,
    pin_label_bytes: u64,
    static_declaration_bytes: u64,
}

#[path = "node_insert/indexes_build.rs"]
mod indexes_build;
#[path = "node_insert/indexes_mutations.rs"]
mod indexes_mutations;
#[path = "node_insert/working_insert.rs"]
mod working_insert;

pub(crate) use working_insert::{NodeCreateBirth, validate_persisted};
pub(super) use working_insert::NodeInsert;

#[cfg(test)]
#[path = "node_insert_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "generic_record_metrics_tests.rs"]
mod generic_record_metrics_tests;

#[cfg(test)]
#[path = "node_insert/inline_tests.rs"]
mod inline_tests;
