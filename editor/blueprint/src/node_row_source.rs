//! 蓝图节点行数据源门面：定义节点视图、度量结果与错误类型，并聚合引用、属性、计量与预编译模式子模块。

//! One borrowed node-row definition for cold measurement and owning projection.
//! References are typed recipes until reservation succeeds. Opaque author JSON
//! is streamed into counters; no NodeData clone, JSON tree, or snapshot is used
//! to discover the cost of the owning row.
use crate::action_schema_source::{
    self as actions, ActionSchemaSource, SchemaBuildError, SchemaContainerLayout,
    SchemaPreparationCost,
};
use crate::node_row_schema_plan::{
    CanonicalRowGrammar, RecordRowSchemaPlan, RowExpression, RowPlanCosts, RowVariable,
};
use crate::{
    BlueprintDefinition, BlueprintNode, BlueprintNodeDefinition, GraphTarget, NodeData, NodeId,
    NodeIntent, NodeProperty, NodeTemplate, PinType,
};
use blueprint_definition::{
    BindingId, BlueprintPinId, DefinitionId, EventId, ExportId, GraphId, ImportId, LocalVariableId,
    NodePropertyRef, VariableId,
};
use cell_id::CellId;
use cell_semantics::{
    SemanticActionDescriptor, SemanticName, SemanticNode, SemanticOrigin, SemanticPath,
    SemanticProperty, SemanticRef, SemanticRelation, SemanticState, SemanticValue,
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fmt::{self, Write as _},
    io::Write,
    mem::size_of,
};

#[derive(Clone, Copy)]
pub(crate) struct NodeRecordView<'a> {
    pub id: NodeId,
    pub template: NodeTemplate,
    pub title: &'a str,
    pub enabled: bool,
    pub property: NodePropertyRef<'a>,
    author_property: Option<&'a NodeProperty>,
    pub format_text_arguments: usize,
}
impl<'a> NodeRecordView<'a> {
    pub(crate) fn from_author(node: &'a NodeData) -> Self {
        Self {
            id: node.id,
            template: node.template,
            title: &node.title,
            enabled: node.enabled,
            property: node.property.borrowed_source(),
            author_property: Some(&node.property),
            format_text_arguments: node.format_text_arguments,
        }
    }
    pub(crate) fn from_property_source(
        id: NodeId,
        template: NodeTemplate,
        title: &'a str,
        enabled: bool,
        property: NodePropertyRef<'a>,
        format_text_arguments: usize,
    ) -> Self {
        Self {
            id,
            template,
            title,
            enabled,
            property,
            format_text_arguments,
            author_property: None,
        }
    }
    pub(crate) fn from_visual(node: &'a BlueprintNode) -> Self {
        Self {
            id: node.id,
            template: node.template,
            title: &node.title,
            enabled: node.enabled,
            property: node.property.borrowed_source(),
            author_property: Some(&node.property),
            format_text_arguments: node.format_text_arguments,
        }
    }
}
#[derive(Clone, Copy, Default)]
pub(crate) struct RowOverrides<'a> {
    pub title: Option<&'a str>,
    pub enabled: Option<bool>,
}
/// Trusted immutable lookup bridge, identical to the signature recipe bridge.
/// The owner verifies matches_base before supplying it and derives both numbers
/// from that actual cached source. No caller-supplied eligibility flag exists.
#[derive(Clone, Copy)]
pub(crate) struct RowSignatureLookup<'a> {
    pub lookup: &'a dyn blueprint_definition::SignatureLookup,
    pub source_work: u64,
    pub source_temporary: u64,
}
pub(crate) struct NodeRowSource<'a> {
    pub document: CellId,
    pub graph: GraphTarget,
    pub node: NodeRecordView<'a>,
    pub geometry: [f32; 4],
    pub selected: bool,
    pub registry: &'a BlueprintNodeDefinition,
    /// Some selects the normalized author projection, shared by full/local rows.
    pub definition: Option<&'a BlueprintDefinition>,
    pub signature_lookup: Option<RowSignatureLookup<'a>>,
    pub actions: &'a ActionSchemaSource<'a>,
    pub overrides: RowOverrides<'a>,
    /// A trusted, already measured bound for this exact author record. It pays
    /// opaque-property traversal before any serde serializer is invoked.
    pub record_compact_upper: u64,
}
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NodeRowMetrics {
    pub native_bytes: u64,
    pub compact_bytes: u64,
    pub body_native_bytes: u64,
    pub body_compact_bytes: u64,
    pub label_compact_bytes: u64,
    pub title_value_compact_bytes: u64,
    pub enabled_value_compact_bytes: u64,
    pub state_enabled_compact_bytes: u64,
    pub work_units: u64,
    pub temporary_bytes: u64,
    pub eligibility_work_units: u64,
    pub eligibility_temporary_bytes: u64,
}
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RowBuildError<E> {
    Reservation(E),
    Source(&'static str),
    MissingAffordance { operation: &'static str },
}
pub(crate) struct MeasuredNodeRow<'s, 'a> {
    source: &'s NodeRowSource<'a>,
    metrics: NodeRowMetrics,
    prepared: Option<&'s PreparedRowSchema<'a>>,
}
impl MeasuredNodeRow<'_, '_> {
    pub(crate) fn metrics(&self) -> NodeRowMetrics {
        self.metrics
    }
}
fn add(a: u64, b: u64) -> Result<u64, &'static str> {
    a.checked_add(b).ok_or("node row metric overflow")
}
fn mul(a: u64, b: u64) -> Result<u64, &'static str> {
    a.checked_mul(b).ok_or("node row metric overflow")
}
fn name(value: &str) -> Result<SemanticName, &'static str> {
    SemanticName::new(value).map_err(|_| "invalid node row semantic name")
}

mod metering;
mod prepared_schema;
mod properties;
mod references;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use metering::measure_node_row;
pub(crate) use metering::{materialize_node_row, utility_node_row};
use metering::{
    Meter, SchemaEffects, map_schema_error, measure_node_row_inner, path_len,
};
#[cfg(test)]
use metering::json_count;
#[cfg(test)]
pub(crate) use prepared_schema::RowSchemaUpper;
pub(crate) use prepared_schema::{
    PreparedRowSchema, RegistryRowSchemaSource, measure_node_row_prepared, prepare_row_schema,
};
use prepared_schema::{PreparedRowAction, ROW_ACTION_ROLES};
use properties::{PropertyVisitor, ValueSource, with_node_value};
pub(crate) use references::{
    RefPath, RefSource, ReferenceProjection, measure_node_reference, measure_pin_reference,
};
use references::{LOCAL_PARTS, RefTarget, ReferenceSchema, SymbolId, member_schema};
