//! Numeric row schema plans emitted by the unique RowSource schema walk.
//! Raw input supplies structural counts only. It cannot supply a fee, choose a
//! plan by a library name, or replace the schema's normalization expressions.
use crate::NodeTemplate;
use crate::action_schema_source::{SchemaPreparationCost, SchemaSourceIdentity};
use crate::node_row_source::RowBuildError;
use std::{collections::BTreeMap, mem::size_of};

pub(crate) const ROW_VARIABLES: usize = 19;
#[derive(Clone, Copy, Debug)]
#[repr(usize)]
#[allow(dead_code)] // Positional indices matching `RawNodeRowShape::variables` layout
pub(crate) enum RowVariable {
    TitleUtf8,
    PropertyUtf8,
    PropertyStrings,
    PropertyScalars,
    PropertyEntries,
    PropertyItems,
    PropertyContainers,
    RecordUtf8,
    RecordStrings,
    RecordScalars,
    RecordEntries,
    RecordItems,
    RecordContainers,
    DynamicPins,
    PersistentPins,
    PropertyCanonical,
    RecordCanonical,
    PropertyValues,
    RecordValues,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RawJsonShape {
    pub decoded_string_bytes: u64,
    pub strings: u64,
    pub scalars: u64,
    pub values: u64,
    pub entries: u64,
    pub items: u64,
    pub containers: u64,
}
impl RawJsonShape {
    pub(crate) fn value(&mut self) -> Result<(), &'static str> {
        self.values = add(self.values, 1)?;
        Ok(())
    }
    pub(crate) fn string(&mut self, bytes: usize) -> Result<(), &'static str> {
        self.decoded_string_bytes = add(self.decoded_string_bytes, bytes as u64)?;
        self.strings = add(self.strings, 1)?;
        Ok(())
    }
    pub(crate) fn scalar(&mut self) -> Result<(), &'static str> {
        self.scalars = add(self.scalars, 1)?;
        Ok(())
    }
    pub(crate) fn merge(&mut self, rhs: Self) -> Result<(), &'static str> {
        self.decoded_string_bytes = add(self.decoded_string_bytes, rhs.decoded_string_bytes)?;
        self.strings = add(self.strings, rhs.strings)?;
        self.scalars = add(self.scalars, rhs.scalars)?;
        self.values = add(self.values, rhs.values)?;
        self.entries = add(self.entries, rhs.entries)?;
        self.items = add(self.items, rhs.items)?;
        self.containers = add(self.containers, rhs.containers)?;
        Ok(())
    }
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct RawNodeRowShape {
    pub template: NodeTemplate,
    pub title_utf8: u64,
    pub property: RawJsonShape,
    pub record: RawJsonShape,
    pub dynamic_pins: u64,
    pub persistent_pins: u64,
    pub record_sequence: bool,
    pub property_sequence: bool,
}
impl RawNodeRowShape {
    fn variables(self) -> [u64; ROW_VARIABLES] {
        [
            self.title_utf8,
            self.property.decoded_string_bytes,
            self.property.strings,
            self.property.scalars,
            self.property.entries,
            self.property.items,
            self.property.containers,
            self.record.decoded_string_bytes,
            self.record.strings,
            self.record.scalars,
            self.record.entries,
            self.record.items,
            self.record.containers,
            self.dynamic_pins,
            self.persistent_pins,
            0,
            0,
            self.property.values,
            self.record.values,
        ]
    }
}
/// Coefficients are produced by RowSource's schema mode, with variable author
/// text/opaque fields and optional reference slots. They are not input data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowExpression {
    pub constant: u64,
    pub coefficients: [u64; ROW_VARIABLES],
}
impl Default for RowExpression {
    fn default() -> Self {
        Self {
            constant: 0,
            coefficients: [0; ROW_VARIABLES],
        }
    }
}
impl RowExpression {
    pub(crate) fn constant(value: u64) -> Self {
        Self {
            constant: value,
            ..Default::default()
        }
    }
    pub(crate) fn variable(variable: RowVariable, coefficient: u64) -> Self {
        let mut result = Self::default();
        result.coefficients[variable as usize] = coefficient;
        result
    }
    pub(crate) fn checked_add(self, rhs: Self) -> Result<Self, &'static str> {
        let mut result = Self {
            constant: add(self.constant, rhs.constant)?,
            ..Default::default()
        };
        for index in 0..ROW_VARIABLES {
            result.coefficients[index] = add(self.coefficients[index], rhs.coefficients[index])?;
        }
        Ok(result)
    }
    pub(crate) fn checked_mul(self, coefficient: u64) -> Result<Self, &'static str> {
        let mut result = Self {
            constant: mul(self.constant, coefficient)?,
            ..Default::default()
        };
        for index in 0..ROW_VARIABLES {
            result.coefficients[index] = mul(self.coefficients[index], coefficient)?;
        }
        Ok(result)
    }
    fn evaluate(self, variables: &[u64; ROW_VARIABLES]) -> Result<u64, &'static str> {
        self.coefficients
            .iter()
            .zip(variables)
            .try_fold(self.constant, |total, (coefficient, value)| {
                add(total, mul(*coefficient, *value)?)
            })
    }
}
/// Normalization is part of the current source/codec declaration. In particular
/// property canonical bytes may not refer to either canonical output variable;
/// record canonical bytes may depend on normalized property bytes, never itself.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CanonicalRowGrammar {
    pub property_bytes: RowExpression,
    pub record_bytes: RowExpression,
    pub node_sequence: bool,
    pub property_sequence: bool,
}
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RowPlanCosts {
    pub eligibility_lookups: u64,
    pub measurement_work: RowExpression,
    pub measurement_stage: RowExpression,
    pub materialize_work: RowExpression,
    pub materialize_stage: RowExpression,
    pub native: RowExpression,
    pub compact: RowExpression,
    pub body_native: RowExpression,
    pub body_compact: RowExpression,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct RecordRowSchemaPlan {
    template: NodeTemplate,
    grammar: CanonicalRowGrammar,
    costs: RowPlanCosts,
}
impl RecordRowSchemaPlan {
    /// Only the RowSource schema walk constructs this declaration in production.
    /// This constructor rejects circular normalization before any raw admission.
    pub(crate) fn from_schema_walk(
        template: NodeTemplate,
        grammar: CanonicalRowGrammar,
        costs: RowPlanCosts,
    ) -> Result<Self, &'static str> {
        if grammar.property_bytes.coefficients[RowVariable::PropertyCanonical as usize] != 0
            || grammar.property_bytes.coefficients[RowVariable::RecordCanonical as usize] != 0
            || grammar.record_bytes.coefficients[RowVariable::RecordCanonical as usize] != 0
        {
            return Err("circular row canonical normalization plan");
        }
        Ok(Self {
            template,
            grammar,
            costs,
        })
    }
    fn evaluate(self, source: RawNodeRowShape) -> Result<RawRowAggregate, &'static str> {
        if self.template != source.template {
            return Err("row schema plan belongs to a different actual descriptor");
        }
        if source.record_sequence && !self.grammar.node_sequence {
            return Err("node record sequence is not accepted by current schema");
        }
        if source.property_sequence && !self.grammar.property_sequence {
            return Err("property sequence is not accepted by current schema");
        }
        let mut variables = source.variables();
        let property = self.grammar.property_bytes.evaluate(&variables)?;
        variables[RowVariable::PropertyCanonical as usize] = property;
        let record = self.grammar.record_bytes.evaluate(&variables)?;
        variables[RowVariable::RecordCanonical as usize] = record;
        Ok(RawRowAggregate {
            records: 1,
            eligibility_lookups: self.costs.eligibility_lookups,
            measurement_work: self.costs.measurement_work.evaluate(&variables)?,
            measurement_stage: self.costs.measurement_stage.evaluate(&variables)?,
            materialize_work: self.costs.materialize_work.evaluate(&variables)?,
            materialize_stage: self.costs.materialize_stage.evaluate(&variables)?,
            native: self.costs.native.evaluate(&variables)?,
            compact: self.costs.compact.evaluate(&variables)?,
            body_native: self.costs.body_native.evaluate(&variables)?,
            body_compact: self.costs.body_compact.evaluate(&variables)?,
            record_canonical: record,
            property_canonical: property,
        })
    }
}
/// Source implementation must use the UNIQUE row visitor's schema mode, not a
/// template budget table. Descriptor access is O(1); describe pays its source
/// metadata, action/default fields and any normalization-rule traversal first.
pub(crate) trait RecordRowSchemaSource {
    fn identity(&self) -> SchemaSourceIdentity<'_>;
    fn descriptor_count(&self) -> usize;
    fn describe<E>(
        &self,
        index: usize,
        reserve: &mut impl FnMut(SchemaPreparationCost) -> Result<(), E>,
    ) -> Result<RecordRowSchemaPlan, RowBuildError<E>>;
}
struct OwnedIdentity {
    namespace: String,
    generation: u64,
    schema: u32,
    rules: u32,
}
pub(crate) struct RecordRowSchemas {
    identity: OwnedIdentity,
    entries: BTreeMap<usize, RecordRowSchemaPlan>,
}
fn add(a: u64, b: u64) -> Result<u64, &'static str> {
    a.checked_add(b).ok_or("row schema plan addition overflow")
}
fn mul(a: u64, b: u64) -> Result<u64, &'static str> {
    a.checked_mul(b)
        .ok_or("row schema plan multiplication overflow")
}
fn levels(count: usize) -> u64 {
    u64::from(usize::BITS - count.max(1).leading_zeros())
}
pub(crate) fn prepare_record_schemas<E>(
    source: &impl RecordRowSchemaSource,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<RecordRowSchemas, RowBuildError<E>> {
    reserve(SchemaPreparationCost {
        work_units: size_of::<RecordRowSchemas>() as u64,
        ..Default::default()
    })
    .map_err(RowBuildError::Reservation)?;
    let identity = source.identity();
    let text = add(
        mul(identity.namespace.len() as u64, 2).map_err(RowBuildError::Source)?,
        32,
    )
    .map_err(RowBuildError::Source)?;
    reserve(SchemaPreparationCost {
        work_units: text,
        staged_bytes: text,
        resident_bytes: text,
    })
    .map_err(RowBuildError::Reservation)?;
    let mut result = RecordRowSchemas {
        identity: OwnedIdentity {
            namespace: identity.namespace.to_owned(),
            generation: identity.generation,
            schema: identity.schema,
            rules: identity.rules,
        },
        entries: BTreeMap::new(),
    };
    let count = source.descriptor_count();
    for index in 0..count {
        reserve(SchemaPreparationCost {
            work_units: size_of::<RecordRowSchemaPlan>() as u64,
            ..Default::default()
        })
        .map_err(RowBuildError::Reservation)?;
        let plan = source.describe(index, &mut reserve)?;
        // The key is the actual typed discriminant for this build's ephemeral
        // index. It is never persisted and never grants identity or authority.
        let key = plan.template as usize;
        let path = mul(
            levels(result.entries.len() + 1) + 1,
            (11 * size_of::<(usize, RecordRowSchemaPlan)>() + 12 * size_of::<usize>() + 256) as u64,
        )
        .map_err(RowBuildError::Source)?;
        reserve(SchemaPreparationCost {
            work_units: path,
            staged_bytes: path,
            resident_bytes: path,
        })
        .map_err(RowBuildError::Reservation)?;
        if result.entries.insert(key, plan).is_some() {
            return Err(RowBuildError::Source(
                "duplicate actual row schema descriptor",
            ));
        }
    }
    reserve(SchemaPreparationCost {
        work_units: size_of::<SchemaSourceIdentity<'_>>() as u64,
        ..Default::default()
    })
    .map_err(RowBuildError::Reservation)?;
    let after = source.identity();
    reserve(SchemaPreparationCost {
        work_units: add(
            identity.namespace.len() as u64,
            after.namespace.len() as u64,
        )
        .map_err(RowBuildError::Source)?,
        ..Default::default()
    })
    .map_err(RowBuildError::Reservation)?;
    if identity != after || count != source.descriptor_count() {
        return Err(RowBuildError::Source(
            "row schema source changed during preparation",
        ));
    }
    Ok(result)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RawRowAggregate {
    pub records: u64,
    /// Same-source lookup slots; parent folds actual signature-cache context
    /// work/scratch into the original opening item before decoding.
    pub eligibility_lookups: u64,
    pub measurement_work: u64,
    pub measurement_stage: u64,
    pub materialize_work: u64,
    pub materialize_stage: u64,
    pub native: u64,
    pub compact: u64,
    pub body_native: u64,
    pub body_compact: u64,
    pub record_canonical: u64,
    pub property_canonical: u64,
}
impl RawRowAggregate {
    pub(crate) fn merge(&mut self, rhs: Self) -> Result<(), &'static str> {
        macro_rules! merge {($($field:ident),*)=>{$(self.$field=add(self.$field,rhs.$field)?;)*};}
        merge!(
            records,
            eligibility_lookups,
            measurement_work,
            measurement_stage,
            materialize_work,
            materialize_stage,
            native,
            compact,
            body_native,
            body_compact,
            record_canonical,
            property_canonical
        );
        Ok(())
    }
}
impl RecordRowSchemas {
    pub(crate) fn fold<E>(
        &self,
        source: RawNodeRowShape,
        aggregate: &mut RawRowAggregate,
        mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
    ) -> Result<(), RowBuildError<E>> {
        reserve(SchemaPreparationCost {
            work_units: mul(
                levels(self.entries.len()) + 1,
                (size_of::<usize>() * 4) as u64,
            )
            .map_err(RowBuildError::Source)?,
            ..Default::default()
        })
        .map_err(RowBuildError::Reservation)?;
        let plan = self
            .entries
            .get(&(source.template as usize))
            .ok_or(RowBuildError::Source(
                "actual node template has no prepared row schema",
            ))?;
        aggregate
            .merge(plan.evaluate(source).map_err(RowBuildError::Source)?)
            .map_err(RowBuildError::Source)
    }
    pub(crate) fn matches(&self, identity: SchemaSourceIdentity<'_>) -> bool {
        self.identity.namespace == identity.namespace
            && self.identity.generation == identity.generation
            && self.identity.schema == identity.schema
            && self.identity.rules == identity.rules
    }
}
/// Raw aggregate is the original opening sub-item. Decoded factory counters may
/// enforce it, but cannot create a second larger admission pool after decoding.
pub(crate) fn records_upper(source: RawRowAggregate) -> SchemaPreparationCost {
    SchemaPreparationCost {
        work_units: source.measurement_work,
        staged_bytes: source.measurement_stage,
        resident_bytes: 0,
    }
}
