//! 预编译节点行动作模式、预算上界计算与注册表默认模式描述。

use super::*;

// Semantic affordance roles belong to the row definition. Structural budget
// code only sees the actual descriptors/metrics selected for these roles.
pub(super) const ROW_ACTION_ROLES: [&str; 7] = [
    "blueprint.node_explain",
    "blueprint.node_move",
    "blueprint.node_clone",
    "blueprint.property_set",
    "blueprint.node_delete",
    "blueprint.library_call_rebind",
    "blueprint.library_error_mode",
];
#[derive(Clone, Copy)]
pub(super) struct PreparedRowAction<'a> {
    pub(super) action: actions::ActionSource<'a>,
    pub(super) metrics: actions::ActionSchemaMetrics,
}
/// Owns a copy of the borrowed declaration, never a reference to a stack-local
/// current_source value. Action descriptors and numbers are prepared once per
/// immutable schema; row measurement/emit never rescan the complete catalog.
pub(crate) struct PreparedRowSchema<'a> {
    pub(super) source: ActionSchemaSource<'a>,
    pub(super) roles: [Option<PreparedRowAction<'a>>; ROW_ACTION_ROLES.len()],
}
impl<'a> PreparedRowSchema<'a> {
    pub(super) fn action(&self, operation: &str) -> Option<PreparedRowAction<'a>> {
        ROW_ACTION_ROLES
            .iter()
            .position(|candidate| *candidate == operation)
            .and_then(|index| self.roles[index])
    }
    pub(super) fn matches(&self, source: &ActionSchemaSource<'_>) -> bool {
        self.source.identity == source.identity
            && self.source.flavor == source.flavor
            && self.source.domain == source.domain
            && self.source.segments.len() == source.segments.len()
            && self
                .source
                .segments
                .iter()
                .zip(source.segments)
                .all(|(left, right)| {
                    left.len() == right.len() && std::ptr::eq(left.as_ptr(), right.as_ptr())
                })
    }
    pub(super) fn check<E>(
        &self,
        source: &ActionSchemaSource<'_>,
        reserve: &mut impl FnMut(SchemaPreparationCost) -> Result<(), E>,
    ) -> Result<(), RowBuildError<E>> {
        reserve(SchemaPreparationCost {
            work_units: size_of::<ActionSchemaSource<'_>>() as u64,
            ..Default::default()
        })
        .map_err(RowBuildError::Reservation)?;
        let bytes = add(
            add(
                self.source.identity.namespace.len() as u64,
                source.identity.namespace.len() as u64,
            )
            .map_err(RowBuildError::Source)?,
            add(self.source.domain.len() as u64, source.domain.len() as u64)
                .map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
        reserve(SchemaPreparationCost {
            work_units: add(
                mul(bytes, 2).map_err(RowBuildError::Source)?,
                mul(
                    source.segments.len() as u64,
                    (4 * size_of::<&[actions::OperationSource<'_>]>()) as u64,
                )
                .map_err(RowBuildError::Source)?,
            )
            .map_err(RowBuildError::Source)?,
            ..Default::default()
        })
        .map_err(RowBuildError::Reservation)?;
        if !self.matches(source) {
            return Err(RowBuildError::Source("row action schema source changed"));
        }
        Ok(())
    }
}
pub(crate) fn prepare_row_schema<'a, E>(
    source: ActionSchemaSource<'a>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<PreparedRowSchema<'a>, RowBuildError<E>> {
    reserve(SchemaPreparationCost {
        work_units: size_of::<PreparedRowSchema<'_>>() as u64,
        ..Default::default()
    })
    .map_err(RowBuildError::Reservation)?;
    let mut roles = [None; ROW_ACTION_ROLES.len()];
    for (index, operation) in ROW_ACTION_ROLES.into_iter().enumerate() {
        for segment in source.segments {
            reserve(SchemaPreparationCost {
                work_units: size_of::<&[actions::OperationSource<'_>]>() as u64,
                ..Default::default()
            })
            .map_err(RowBuildError::Reservation)?;
            for candidate in *segment {
                reserve(SchemaPreparationCost {
                    work_units: size_of::<actions::OperationSource<'_>>() as u64,
                    ..Default::default()
                })
                .map_err(RowBuildError::Reservation)?;
                reserve(SchemaPreparationCost {
                    work_units: mul(
                        add(
                            candidate.action.operation.len() as u64,
                            operation.len() as u64,
                        )
                        .map_err(RowBuildError::Source)?,
                        4,
                    )
                    .map_err(RowBuildError::Source)?,
                    ..Default::default()
                })
                .map_err(RowBuildError::Reservation)?;
            }
        }
        if let Some(action) = source.action(operation) {
            let metrics =
                actions::measure_action(&action, layout, &mut reserve).map_err(map_schema_error)?;
            roles[index] = Some(PreparedRowAction { action, metrics });
        }
    }
    Ok(PreparedRowSchema { source, roles })
}
/// Numeric constructor bound produced from the SAME property visitor as emit.
/// Large text is read by length only; opaque author JSON is bounded by the
/// already measured exact record, with no author serializer or owned row.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RowSchemaUpper {
    pub measure_work_units: u64,
    pub measure_staged_bytes: u64,
    pub native_bytes: u64,
    pub compact_bytes: u64,
    pub body_native_bytes: u64,
    pub body_compact_bytes: u64,
    pub materialize_work_units: u64,
    pub materialize_staged_bytes: u64,
}
#[cfg(test)]
impl RowSchemaUpper {
    pub(crate) fn measure<E>(
        source: &NodeRowSource<'_>,
        schema: &PreparedRowSchema<'_>,
        layout: &impl SchemaContainerLayout,
        mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
    ) -> Result<Self, RowBuildError<E>> {
        let mut work = Some(0u64);
        let mut stage = Some(0u64);
        let mut planned = (0, 0);
        let mut sink = |cost: SchemaPreparationCost| {
            // Every addition is bounded by the same checked source sizes used
            // by the row visitor; an overflow is never a lower-cost admission.
            work = work.and_then(|total| total.checked_add(cost.work_units));
            stage = stage.and_then(|total| total.checked_add(cost.staged_bytes));
            reserve(cost)
        };
        schema.check(source.actions, &mut sink)?;
        let measured = measure_node_row_inner(
            source,
            layout,
            &mut sink,
            Some(schema),
            true,
            Some(&mut planned),
            false,
            None,
        )?;
        let metrics = measured.metrics;
        Ok(Self {
            measure_work_units: add(
                work.ok_or(RowBuildError::Source("row construction work overflow"))?,
                planned.0,
            )
            .map_err(RowBuildError::Source)?,
            measure_staged_bytes: add(
                stage.ok_or(RowBuildError::Source("row construction stage overflow"))?,
                planned.1,
            )
            .map_err(RowBuildError::Source)?,
            native_bytes: metrics.native_bytes,
            compact_bytes: metrics.compact_bytes,
            body_native_bytes: metrics.body_native_bytes,
            body_compact_bytes: metrics.body_compact_bytes,
            materialize_work_units: metrics.work_units,
            materialize_staged_bytes: add(metrics.native_bytes, metrics.temporary_bytes)
                .map_err(RowBuildError::Source)?,
        })
    }
    pub(crate) fn measurement(self) -> SchemaPreparationCost {
        SchemaPreparationCost {
            work_units: self.measure_work_units,
            staged_bytes: self.measure_staged_bytes,
            resident_bytes: 0,
        }
    }
}
pub(crate) fn measure_node_row_prepared<'s, 'a, E>(
    source: &'s NodeRowSource<'a>,
    schema: &'s PreparedRowSchema<'a>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<MeasuredNodeRow<'s, 'a>, RowBuildError<E>> {
    schema.check(source.actions, &mut reserve)?;
    measure_node_row_inner(
        source,
        layout,
        reserve,
        Some(schema),
        false,
        None,
        false,
        None,
    )
}

/// Actual Env/default descriptors drive the same schema walk as current rows.
/// `schema_id_seed` is used only by the borrowed default codec's ID-width work;
/// all reference slots in this walk are non-emittable schema references.
pub(crate) struct RegistryRowSchemaSource<'a, L> {
    pub registry: &'a crate::BlueprintNodeRegistry,
    pub schema: &'a PreparedRowSchema<'a>,
    pub layout: &'a L,
    pub schema_id_seed: NodeId,
}
impl<L: SchemaContainerLayout> crate::node_row_schema_plan::RecordRowSchemaSource
    for RegistryRowSchemaSource<'_, L>
{
    fn identity(&self) -> actions::SchemaSourceIdentity<'_> {
        self.schema.source.identity
    }
    fn descriptor_count(&self) -> usize {
        self.registry.definitions().len()
    }
    fn describe<E>(
        &self,
        index: usize,
        reserve: &mut impl FnMut(SchemaPreparationCost) -> Result<(), E>,
    ) -> Result<RecordRowSchemaPlan, RowBuildError<E>> {
        reserve(SchemaPreparationCost {
            work_units: size_of::<BlueprintNodeDefinition>() as u64,
            ..Default::default()
        })
        .map_err(RowBuildError::Reservation)?;
        let definition = self
            .registry
            .definitions()
            .get(index)
            .ok_or(RowBuildError::Source(
                "actual row descriptor index is absent",
            ))?;
        // The default factory is a borrowed protocol source. It creates neither
        // NodeData nor NodeProperty nor an owning pin inventory.
        let default = NodeData::default_source(self.schema_id_seed, definition.template);
        describe_default_row_schema(&default, definition, self.schema, self.layout, reserve)
    }
}
pub(super) fn map_default_error<E>(error: blueprint_definition::DefaultNodeBuildError<E>) -> RowBuildError<E> {
    match error {
        blueprint_definition::DefaultNodeBuildError::Reservation(error) => {
            RowBuildError::Reservation(error)
        }
        blueprint_definition::DefaultNodeBuildError::Definition(_) => RowBuildError::Source(
            "default node schema source is invalid or exceeds its structural budget",
        ),
    }
}
/// Describes variable source leaves and all source-declared optional slots.
/// No owning default node, semantic row, JSON tree or full snapshot is produced.
pub(crate) fn describe_default_row_schema<E>(
    default: &blueprint_definition::DefaultNodeSource,
    definition: &BlueprintNodeDefinition,
    schema: &PreparedRowSchema<'_>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<RecordRowSchemaPlan, RowBuildError<E>> {
    let measured_default = blueprint_definition::measure_default_node(default, |cost| {
        reserve(SchemaPreparationCost {
            work_units: cost.work_units,
            staged_bytes: cost.staged_bytes,
            resident_bytes: cost.resident_bytes,
        })
    })
    .map_err(map_default_error)?;
    let default_metrics = measured_default.metrics();
    if default.template() != definition.template {
        return Err(RowBuildError::Source(
            "default row and actual descriptor differ",
        ));
    }
    let raw = default.id().into_raw();
    let source = NodeRowSource {
        document: raw,
        graph: GraphTarget::Definition {
            definition: DefinitionId::from_raw(raw),
            graph: GraphId::from_raw(raw),
        },
        node: NodeRecordView::from_property_source(
            default.id(),
            default.template(),
            default.title(),
            default.enabled(),
            default.property(),
            default.format_text_arguments(),
        ),
        geometry: [0.; 4],
        selected: false,
        registry: definition,
        definition: None,
        signature_lookup: None,
        actions: &schema.source,
        overrides: RowOverrides::default(),
        record_compact_upper: 0,
    };
    let mut paid_work = Some(0u64);
    let mut paid_stage = Some(0u64);
    let mut planned = (0, 0);
    let mut effects = SchemaEffects::default();
    let mut sink = |cost: SchemaPreparationCost| {
        paid_work = paid_work.and_then(|n| n.checked_add(cost.work_units));
        paid_stage = paid_stage.and_then(|n| n.checked_add(cost.staged_bytes));
        reserve(cost)
    };
    schema.check(source.actions, &mut sink)?;
    let measured = measure_node_row_inner(
        &source,
        layout,
        &mut sink,
        Some(schema),
        true,
        Some(&mut planned),
        true,
        Some(&mut effects),
    )?;
    let metrics = measured.metrics();
    let fixed_work = add(
        paid_work.ok_or(RowBuildError::Source("row schema work overflow"))?,
        planned.0,
    )
    .map_err(RowBuildError::Source)?;
    let fixed_stage = add(
        paid_stage.ok_or(RowBuildError::Source("row schema stage overflow"))?,
        planned.1,
    )
    .map_err(RowBuildError::Source)?;
    let expression = |constant, variable: RowExpression| {
        RowExpression::constant(constant)
            .checked_add(variable)
            .map_err(RowBuildError::Source)
    };
    let native = expression(metrics.native_bytes, effects.native)?;
    let compact = expression(metrics.compact_bytes, effects.compact)?;
    let body_native = expression(metrics.body_native_bytes, effects.native)?;
    let body_compact = expression(metrics.body_compact_bytes, effects.compact)?;
    let emit_variable = effects
        .native
        .checked_mul(8)
        .and_then(|n| n.checked_add(effects.compact.checked_mul(4)?))
        .and_then(|n| n.checked_add(effects.property_work))
        .map_err(RowBuildError::Source)?;
    let costs = RowPlanCosts {
        eligibility_lookups: effects.eligibility_lookups,
        measurement_work: expression(fixed_work, effects.measurement_work)?,
        measurement_stage: RowExpression::constant(fixed_stage),
        materialize_work: expression(metrics.work_units, emit_variable)?,
        materialize_stage: expression(
            add(metrics.native_bytes, metrics.temporary_bytes).map_err(RowBuildError::Source)?,
            effects.native,
        )?,
        native,
        compact,
        body_native,
        body_compact,
    };
    // Normalization uses current decoded structure, never raw byte length. The
    // actual default codec envelope covers current optional/default field and
    // struct-sequence key expansion per container; a protocol/descriptor change
    // rebuilds it. Compound data stays charged by actual strings/scalars/items.
    let frame = default_metrics.compact_bytes;
    let json = |utf8,
                strings,
                scalars,
                entries,
                items,
                containers|
     -> Result<RowExpression, &'static str> {
        RowExpression::constant(frame)
            .checked_add(RowExpression::variable(utf8, 6))?
            .checked_add(RowExpression::variable(strings, 2))?
            .checked_add(RowExpression::variable(scalars, 24))?
            .checked_add(RowExpression::variable(entries, 2))?
            .checked_add(RowExpression::variable(items, 2))?
            .checked_add(RowExpression::variable(containers, add(frame, 2)?))
    };
    let grammar = CanonicalRowGrammar {
        property_bytes: json(
            RowVariable::PropertyUtf8,
            RowVariable::PropertyStrings,
            RowVariable::PropertyScalars,
            RowVariable::PropertyEntries,
            RowVariable::PropertyItems,
            RowVariable::PropertyContainers,
        )
        .map_err(RowBuildError::Source)?,
        record_bytes: json(
            RowVariable::RecordUtf8,
            RowVariable::RecordStrings,
            RowVariable::RecordScalars,
            RowVariable::RecordEntries,
            RowVariable::RecordItems,
            RowVariable::RecordContainers,
        )
        .map_err(RowBuildError::Source)?,
        node_sequence: true,
        property_sequence: true,
    };
    RecordRowSchemaPlan::from_schema_walk(default.template(), grammar, costs)
        .map_err(RowBuildError::Source)
}
