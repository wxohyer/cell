//! 实际作者行的正文指标。行定义只存在于NodeRowSource；这里保留派生数字，
//! 不创建SemanticNode、不选择默认节点，也不缓存presentation的四个数字。
use super::*;
use crate::action_schema_source::{ActionSchemaFlavor, current_source};
use crate::node_row_source::{
    NodeRecordView, NodeRowSource, RowOverrides, materialize_node_row, measure_node_row_prepared,
};
pub(super) fn row_error(
    error: crate::node_row_source::RowBuildError<ProjectCommandError>,
) -> ProjectCommandError {
    match error {
        crate::node_row_source::RowBuildError::Reservation(error) => error,
        crate::node_row_source::RowBuildError::Source(message) => invalid(message),
        crate::node_row_source::RowBuildError::MissingAffordance { operation } => {
            invalid(format!("author action source is missing {operation}"))
        }
    }
}
pub(super) fn measure_body(
    asset: AssetId,
    definition: &BlueprintDefinition,
    graph: GraphId,
    node: &NodeData,
    registry: &BlueprintNodeRegistry,
    record_compact_upper: u64,
    row_schema: &crate::node_row_source::PreparedRowSchema<'static>,
    lookup: &super::signature_metrics::SignatureMetrics,
    mut reserve: impl FnMut(
        crate::action_schema_source::SchemaPreparationCost,
    ) -> Result<(), ProjectCommandError>,
) -> Result<node_insert::NodeBodyProjection, ProjectCommandError> {
    let actions = current_source(ActionSchemaFlavor::Behavior);
    let source = NodeRowSource {
        document: asset.into_raw(),
        graph: GraphTarget::Definition {
            definition: definition.id,
            graph,
        },
        node: NodeRecordView::from_author(node),
        geometry: [0.; 4],
        selected: false,
        registry: registry.definition(node.template),
        definition: Some(definition),
        signature_lookup: Some(lookup.row_lookup(&node.property)?),
        actions: &actions,
        overrides: RowOverrides::default(),
        record_compact_upper,
    };
    // The original opening/transition reservation includes the separate actual
    // row measurement item. No owning row is emitted to discover this metric.
    let measured = measure_node_row_prepared(
        &source,
        row_schema,
        &crate::schema_environment::layout,
        &mut reserve,
    )
    .map_err(row_error)?;
    node_insert::NodeBodyProjection::checked(measured.metrics())
}
impl Working {
    pub(super) fn common_row(
        &self,
        graph: GraphId,
        image: &NodeImage,
    ) -> Result<cell_semantics::SemanticNode, ProjectCommandError> {
        let actions = current_source(ActionSchemaFlavor::Behavior);
        let source = NodeRowSource {
            document: self.base.asset.into_raw(),
            graph: GraphTarget::Definition {
                definition: self.base.document.definition().id,
                graph,
            },
            node: NodeRecordView::from_author(&image.node),
            geometry: image.presentation.as_ref().map_or_else(
                || {
                    let size = image.node.template.default_size_array();
                    [0., 0., size[0], size[1]]
                },
                |p| [p.position[0], p.position[1], p.size[0], p.size[1]],
            ),
            selected: false,
            registry: self.base.registry.definition(image.node.template),
            definition: Some(self.base.document.definition()),
            signature_lookup: Some(
                self.signature_metrics
                    .as_ref()
                    .ok_or_else(|| invalid("row signature lookup missing"))?
                    .row_lookup(&image.node.property)?,
            ),
            actions: &actions,
            overrides: RowOverrides::default(),
            record_compact_upper: self
                .indexes()
                .node_compact_bytes((graph, image.node.id))
                .ok_or_else(|| invalid("current record metric missing"))?
                as u64,
        };
        let measured = measure_node_row_prepared(
            &source,
            self.base
                .environment
                .as_ref()
                .ok_or_else(|| invalid("row environment missing"))?
                .row_schema(),
            &crate::schema_environment::layout,
            |_| Ok::<_, ProjectCommandError>(()),
        )
        .map_err(row_error)?;
        materialize_node_row(measured, |_| Ok::<_, ProjectCommandError>(())).map_err(row_error)
    }
}

/// Exact substitutions for the shared NodeData field codec. Every other author
/// byte and projection field keeps the same immutable source. No property tree,
/// declaration slice, signature or old title is serialized to update the cache.
pub(super) fn public_replacement(
    old: node_insert::NodeRecordMetrics,
    before: &NodeData,
    after: &NodeData,
    edit: &FieldDelta,
) -> Result<Option<node_insert::NodeRecordMetrics>, ProjectCommandError> {
    if old.projection.body_compact == 0 {
        return Ok(None);
    }
    let replace = |total: u32, a: u64, b: u64| -> Result<u32, ProjectCommandError> {
        let value = u64::from(total)
            .checked_sub(a)
            .and_then(|n| n.checked_add(b))
            .ok_or_else(|| invalid("public field metric substitution overflow"))?;
        u32::try_from(value).map_err(|_| invalid("public field metric exceeds root bound"))
    };
    let text = |n: usize| -> Result<u64, ProjectCommandError> {
        (n as u64)
            .checked_mul(2)
            .and_then(|n| n.checked_add(32))
            .ok_or_else(|| invalid("public text metric overflow"))
    };
    let mut next = old;
    match edit {
        FieldDelta::Title { .. } => {
            let old_q = u64::from(old.projection.label_compact);
            let new_q = node_budget::compact_count(after.title.as_str())?;
            let old_text = text(before.title.len())?;
            let new_text = text(after.title.len())?;
            next.native = replace(old.native, old_text, new_text)?;
            next.compact_bytes =
                std::num::NonZeroU32::new(replace(old.compact_bytes.get(), old_q, new_q)?)
                    .ok_or_else(|| invalid("empty node record metric"))?;
            next.projection.body_native =
                replace(old.projection.body_native, 2 * old_text, 2 * new_text)?;
            next.projection.body_compact =
                replace(old.projection.body_compact, 2 * old_q, 2 * new_q)?;
            next.projection.label_compact = replace(old.projection.label_compact, old_q, new_q)?;
            next.projection.title_value_compact =
                replace(old.projection.title_value_compact, old_q, new_q)?;
            // The same RowSource formula is 8*native +4*compact +property
            // text visits + unchanged action/eligibility work. Title occurs in
            // label and one Text property; only the latter enters props.work.
            next.projection.row_work = replace(
                old.projection.row_work,
                16 * old_text + 8 * old_q + before.title.len() as u64,
                16 * new_text + 8 * new_q + after.title.len() as u64,
            )?;
        }
        FieldDelta::Enabled { .. } => {
            let old_q = u64::from(old.projection.state_enabled_compact);
            let new_q = node_budget::compact_count(&after.enabled)?;
            next.compact_bytes =
                std::num::NonZeroU32::new(replace(old.compact_bytes.get(), old_q, new_q)?)
                    .ok_or_else(|| invalid("empty node record metric"))?;
            next.projection.body_compact =
                replace(old.projection.body_compact, 2 * old_q, 2 * new_q)?;
            next.projection.enabled_value_compact =
                replace(old.projection.enabled_value_compact, old_q, new_q)?;
            next.projection.state_enabled_compact =
                replace(old.projection.state_enabled_compact, old_q, new_q)?;
            next.projection.row_work = replace(old.projection.row_work, 8 * old_q, 8 * new_q)?;
        }
        _ => return Ok(None),
    }
    Ok(Some(next))
}

pub(super) struct MeasurementMeter {
    remaining_work: u64,
    remaining_stage: u64,
}
impl MeasurementMeter {
    pub(super) fn new(credit: crate::action_schema_source::SchemaPreparationCost) -> Self {
        Self {
            remaining_work: credit.work_units,
            remaining_stage: credit.staged_bytes,
        }
    }
    pub(super) fn reserve(
        &mut self,
        c: crate::action_schema_source::SchemaPreparationCost,
    ) -> Result<(), ProjectCommandError> {
        self.remaining_work = self
            .remaining_work
            .checked_sub(c.work_units)
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "row measurement exceeds prepaid work",
                )
            })?;
        self.remaining_stage = self
            .remaining_stage
            .checked_sub(c.staged_bytes)
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "row measurement exceeds prepaid scratch",
                )
            })?;
        Ok(())
    }
}
