//! Allocation projections for the closed Blueprint author DTOs and persistent
//! collections. These are conservative native allocation bounds, never RSS.
//! No author JSON or SemanticSnapshot is produced by the native visitor.
use super::*;
#[path = "node_budget/common_field_adapter.rs"]
mod common_field_adapter;
#[path = "node_budget/common_field_cost.rs"]
mod common_field_cost;
#[path = "node_budget/creation_profiles.rs"]
pub(super) mod creation_profiles;
pub(super) fn common_fields_fit(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<bool, ProjectCommandError> {
    common_field_adapter::fits(state, request, wire)
}
#[path = "node_budget/json_owning.rs"]
mod json_owning;
#[path = "node_budget/move_budget.rs"]
mod move_budget;
pub(super) use move_budget::{
    inline_prepare as indexed_move_prepare_upper,
    inline_transition as indexed_move_transition_upper,
};
#[path = "node_budget/node_delete_budget.rs"]
mod node_delete_budget;
pub(super) use node_delete_budget::delete_witness_shape;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn delete_components_for_test() -> serde_json::Value {
    node_delete_budget::components_for_test()
}
#[path = "node_budget/pin_shape_budget.rs"]
mod pin_shape_budget;
pub(super) use pin_shape_budget::pin_witness_shape;
#[path = "node_budget/property_growth.rs"]
mod property_growth;
#[cfg(test)]
#[path = "node_budget/property_relations.rs"]
mod property_relations;
#[path = "node_budget/property_scope_budget.rs"]
mod property_scope_budget;
use property_scope_budget::field as fee_field;
#[path = "node_budget/catalog_cost.rs"]
pub(super) mod catalog_cost;
#[path = "node_budget/domain_environment.rs"]
pub(crate) mod domain_environment;
#[path = "node_budget/type_resolution_cost.rs"]
pub(super) mod type_resolution_cost;
#[path = "node_budget/type_resolution_raw.rs"]
pub(super) mod type_resolution_raw;
#[path = "node_budget/ui_validation_budget.rs"]
mod ui_validation_budget;
use serde::{
    de::{DeserializeSeed, MapAccess, SeqAccess, Visitor},
    ser::{
        self, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
        SerializeTupleStruct, SerializeTupleVariant,
    },
};
use std::{fmt, mem::size_of};

#[cfg(test)]
std::thread_local! { static JSON_OUTPUT_WORK:std::cell::Cell<u64> = const {std::cell::Cell::new(0)}; }
#[cfg(test)]
pub(super) fn record_json_output_work(bytes: u64) {
    JSON_OUTPUT_WORK.with(|n| n.set(n.get().checked_add(bytes).expect("test JSON work counter")));
}
#[cfg(test)]
pub(super) fn reset_json_output_work() {
    JSON_OUTPUT_WORK.with(|n| n.set(0));
}
#[cfg(test)]
pub(super) fn json_output_work() -> u64 {
    JSON_OUTPUT_WORK.with(|n| n.get())
}
/// Owning compact serializer with no output buffer or temporary JSON tree.

#[path = "node_budget/create_profiles.rs"]
mod create_profiles;
#[path = "node_budget/native_sizing.rs"]
mod native_sizing;
#[path = "node_budget/opening_shape.rs"]
mod opening_shape;
#[path = "node_budget/transition_and_prepare.rs"]
mod transition_and_prepare;
#[path = "node_budget/working_metrics.rs"]
mod working_metrics;

#[allow(unused_imports)]
use create_profiles::*;
#[allow(unused_imports)]
use native_sizing::*;
#[allow(unused_imports)]
use opening_shape::*;
#[allow(unused_imports)]
use transition_and_prepare::*;
#[allow(unused_imports)]
use working_metrics::*;

pub(crate) use create_profiles::schema_raw_shape;
pub(super) use create_profiles::{
    CreateProfile, CreateProfiles, LibraryCreationMetrics, create_profiles,
    library_creation_measure_work,
};
pub(crate) use native_sizing::schema_allocation_shapes;
pub(super) use native_sizing::{
    caller_arc_shallow, compact_count, compact_node_bytes, map, members, native, sum,
};
#[allow(unused_imports)]
use native_sizing::{
    AUTHOR_VALUE_VIEW, Native, RECORD_SCALAR_SCRATCH, SizingError, cache_refresh_work,
    inline_native, record_metric_work,
};
#[allow(unused_imports)]
use opening_shape::{CurrentPlace, Seed, Shape};
pub(crate) use opening_shape::{canonical_upper, opening_upper};
#[cfg(test)]
pub(super) use opening_shape::{opening_analysis, opening_bound_after_reservation};
pub(super) use opening_shape::{OpeningRoot, opening_analysis_for, opening_upper_for};
pub(crate) use transition_and_prepare::{
    prepare_for_source, resource_create_upper, validate_program_action_source,
};
#[cfg(test)]
pub(super) use transition_and_prepare::registry_native;
pub(super) use transition_and_prepare::{
    cost_graph, cost_key, fee_id, interface_native, prepare_upper, profiles_native,
    transition_upper, variable_native, witness_created_node_shape,
};
pub(super) use working_metrics::{
    sequence_nominal_comparison, sequence_shape_native, symbolic_pin_reference_metrics,
    ui_validation_upper,
};

#[cfg(test)]
#[path = "node_budget/inline_tests.rs"]
mod inline_tests;

#[cfg(test)]
#[path = "node_budget/property_birth_budget_tests.rs"]
mod property_birth_budget_tests;

#[cfg(test)]
#[path = "node_budget/type_resolution_cost_tests.rs"]
mod type_resolution_cost_tests;

#[cfg(test)]
#[path = "node_budget/current_shape_tests.rs"]
mod current_shape_tests;

