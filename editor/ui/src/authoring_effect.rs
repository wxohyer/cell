//! UI 编排效果门面：定义内联 UI 编排命令的变更记录、见证结构与公开入口，并拆分预算迁移、补丁编解码及测试子模块。
use super::*;
use blueprint_editor::behavior::graph_actions::HostPricing;
#[cfg(test)]
use cell_project::ProjectDomainAdapter;
use cell_project::{ProjectCommandId, ProjectDomainPrepareContext, ProjectEditCursor};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const UI_AUTHORING_EFFECT_SCHEMA: &str = "cell.ui.authoring_effect";
const UI_AUTHORING_NOOP_SCHEMA: &str = "cell.ui.authoring_noop";
const MAX_REQUEST_BYTES: usize = 256 * 1024;
const MAX_PATCHES: usize = 8192;
#[cfg(test)]
const MAX_PATH_DEPTH: usize = 48;
#[path = "current_behavior.rs"]
mod current_behavior;
#[path = "current_budget.rs"]
pub(super) mod current_budget;
#[path = "current_plan.rs"]
mod current_plan;
#[path = "current_forward_cause.rs"]
pub(crate) mod forward_cause;
pub(crate) use current_budget::property_prepare;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "current_request_hint_tests.rs"]
mod current_request_hint_tests;
#[cfg(test)]
#[path = "authoring_record_mirror_tests.rs"]
pub(crate) mod record_test_mirror;

/// This list is the actual Reference producer, not merely the discover schema.
/// Cross-resource/source replacement and arbitrary business bindings are absent.
pub(crate) const OPERATIONS: &[&str] = &[
    "ui.property_set",
    "ui.properties_set",
    "ui.widget_create",
    "ui.widget_paste",
    "ui.widget_duplicate",
    "ui.widget_replace_content",
    "ui.widget_delete",
    "ui.widget_reparent",
    "ui.widget_reorder",
    "ui.layout_set",
    "ui.stylesheet_set",
    "ui.plot_curve_create",
    "ui.plot_curve_set",
    "ui.plot_curve_remove",
    "behavior.ensure",
    "behavior.event_handler_ensure",
    "behavior.event_handler_bind",
    "behavior.graph_create",
    "behavior.graph_rename",
    "behavior.graph_delete",
    "behavior.function_create",
    "behavior.task_create",
    "behavior.variable_create",
    "behavior.variable_set",
    "behavior.variable_delete",
    "behavior.local_create",
    "behavior.local_set",
    "behavior.local_delete",
    "behavior.interface_create",
    "behavior.interface_set",
    "behavior.interface_delete",
    "behavior.binding_create",
    "behavior.local_bind",
    "behavior.slot_initial_set",
    "behavior.host_node_create",
    "behavior.local_reference_create",
    "behavior.graph_actions",
    "blueprint.node_create",
    "blueprint.node_delete",
    "blueprint.nodes_delete",
    "blueprint.pin_connect",
    "blueprint.pin_disconnect",
    "blueprint.property_set",
    "blueprint.node_move",
    "blueprint.nodes_move",
    "blueprint.library_call_create",
    "blueprint.library_error_mode",
];
pub(super) fn is_local_operation(operation: &str) -> bool {
    current_plan::handles(operation) || matches!(operation, "ui.property_set" | "ui.properties_set")
}
pub(crate) fn handles(operation: &str) -> bool {
    OPERATIONS.contains(&operation) && !matches!(operation, "ui.property_set" | "ui.properties_set")
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Birth {
    project: db::ProjectId,
    asset: AssetId,
    command_id: ProjectCommandId,
    source_cursor: ProjectEditCursor,
}
impl Birth {
    fn from_context(c: &ProjectDomainPrepareContext) -> Self {
        Self {
            project: c.project(),
            asset: c.asset(),
            command_id: c.command_id(),
            source_cursor: c.source_cursor(),
        }
    }
    fn context(&self) -> ProjectDomainPrepareContext {
        ProjectDomainPrepareContext::new(
            self.project,
            self.asset,
            self.command_id,
            self.source_cursor,
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum Segment {
    Key(String),
    Index(u32),
    Node(UiNodeId),
    Child(UiNodeId),
    Series(cell_ui::plot::PlotSeriesId),
    Blueprint(blueprint_editor::BlueprintDefinitionRecordKey),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "presence", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Record {
    Missing,
    Present { value: Value },
}
impl Record {
    #[cfg(test)]
    fn value(&self) -> Option<&Value> {
        match self {
            Self::Missing => None,
            Self::Present { value } => Some(value),
        }
    }
    fn from(value: Option<&Value>) -> Self {
        value.map_or(Self::Missing, |v| Self::Present { value: v.clone() })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Patch {
    pub(super) path: Vec<Segment>,
    // Option means key/element absence, distinct from an explicit JSON null.
    pub(super) before: Record,
    pub(super) after: Record,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoringEffect {
    schema_id: String,
    schema_version: u32,
    asset: AssetId,
    revision: u64,
    request: cell_semantics::SemanticActionRequest,
    request_bytes: u32,
    birth: Birth,
    plan: current_plan::Mutation,
}

/// Physical UI rows affected by a validated transition, including indirect
/// changes caused by widget retirement (curve removal and slot unbinding).
#[derive(Default)]
pub(crate) struct ChangedPageRows {
    pub(crate) widgets: BTreeSet<UiNodeId>,
    pub(crate) shell: bool,
    pub(crate) attachment: bool,
}

pub(crate) fn changed_page_rows(
    asset: AssetId,
    delta: &Value,
) -> Result<ChangedPageRows, ProjectCommandError> {
    let mut rows = ChangedPageRows::default();
    if delta.get("schema_id").and_then(Value::as_str) == Some(effect::UI_PROPERTY_RECORDS_SCHEMA) {
        let records = PropertyBatch::deserialize(delta).map_err(invalid)?;
        for edit in records.edits {
            rows.widgets.insert(effect::node_ref(asset, &edit.target)?);
        }
        return Ok(rows);
    }
    let effect = AuthoringEffect::deserialize(delta).map_err(invalid)?;
    match effect.plan {
        current_plan::Mutation::Tree {
            records,
            retired_curves,
            unbind,
        } => {
            rows.widgets = records.changed_widget_rows();
            rows.shell = !retired_curves.is_empty();
            rows.attachment = unbind.is_some();
        }
        current_plan::Mutation::Behavior { .. } => rows.attachment = true,
        current_plan::Mutation::Curve { .. } | current_plan::Mutation::Stylesheet { .. } => {
            rows.shell = true
        }
    }
    Ok(rows)
}
pub(super) struct AuthoringNoopWitness {
    revision: u64,
    request: Vec<u8>,
    proof: Value,
}
impl AuthoringNoopWitness {
    pub(super) fn retained_bytes(&self) -> u64 {
        // Fixed proof shape has five tiny keys, schema IDs and one command ID.
        self.request.capacity() as u64 + 2048
    }
}
fn same(a: &Value, b: &Value) -> Result<bool, ProjectCommandError> {
    Ok(match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        // Numeric token equality preserves integer/float representation and -0.
        (Value::Number(a), Value::Number(b)) => a.to_string() == b.to_string(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len()
                && a.iter().zip(b).try_fold(true, |same_so_far, (a, b)| {
                    Ok::<_, ProjectCommandError>(same_so_far && same(a, b)?)
                })?
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter().try_fold(true, |same_so_far, (key, value)| {
                    Ok::<_, ProjectCommandError>(
                        same_so_far
                            && b.get(key)
                                .map(|other| same(value, other))
                                .transpose()?
                                .unwrap_or(false),
                    )
                })?
        }
        _ => false,
    })
}

#[path = "authoring_effect/patch_and_codec.rs"]
mod patch_and_codec;
#[path = "authoring_effect/sequence_and_transition.rs"]
mod sequence_and_transition;

pub(crate) use sequence_and_transition::typed_upper;
pub(super) use sequence_and_transition::{current_transition, request_extent_hint};
use sequence_and_transition::{
    ApplyPhase, add_upper, checked_raw_request, request_bytes, sequence_final_prepare,
    sequence_final_transition,
};

pub(super) use patch_and_codec::{property_records, record_diff, validate_persisted};
use patch_and_codec::{check_wire_size, decode_normalized, validate_local_stylesheet};
#[cfg(test)]
use patch_and_codec::{apply_patch, diff_records, validate_patch};

#[cfg(test)]
#[path = "authoring_effect/tests.rs"]
mod tests;
#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "authoring_effect/formal_tests.rs"]
mod formal_tests;
#[cfg(test)]
#[path = "authoring_effect/plot_tests.rs"]
mod plot_tests;

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "authoring_reuse_tests.rs"]
mod reuse_tests;
