//! 参考资源门面：聚合元数据与拓扑重建、状态迁移与归档、会话暂存方法及单元测试子模块；producer 没有发布权。

use super::*;
use crate::reference_format as refs;
use db::{AssetId, ResourceCatalog};
use std::collections::{BTreeMap, BTreeSet};

#[path = "reference_resources/metadata_and_topology.rs"]
mod metadata_and_topology;
#[path = "reference_resources/session_methods.rs"]
mod session_methods;
#[path = "reference_resources/transition_and_finalize.rs"]
mod transition_and_finalize;

#[cfg(test)]
#[path = "reference_resources/tests.rs"]
mod tests;

pub(super) use metadata_and_topology::reserve_asset_record_payload_copies;
pub(crate) use metadata_and_topology::{
    normalize_active_from_sparse, normalize_known_pins_from_sparse, project_resource_metadata,
    raw_resource_candidate, rebuild_reference_topology, reference_create_asset_id,
    resource_change_id, resource_image_id, resource_projection_token, same_resource_metadata,
};
#[cfg(test)]
use metadata_and_topology::{project_owned_resource_metadata, reserve_active_business_records};

#[cfg(feature = "memory-first-authoring")]
pub(super) use transition_and_finalize::ResourceStage;
pub(crate) use transition_and_finalize::{
    allocation_eq, archive_from_state, copy_allocation, finalize_reference_resource_change,
    is_topology_command, normalize_copy_proposal, rebuild_and_finalize_owned_candidate,
    resource_transition_changes,
};
#[cfg(test)]
use transition_and_finalize::{
    finalize_resource_change_inner, into_resource_topology_endpoint,
    require_partial_resource_proposal,
};
