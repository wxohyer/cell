//! 同源动作schema的共享不可变环境。正式入口由原Project预算先准备；
//! 纯候选getter使用同一构造内核，不授予Project作者或持久化权限。
use crate::action_schema_source::*;
use cell_project::{
    ProjectCommandError, ProjectDomainPreparationBudget, ProjectDomainSchema, ProjectErrorCode,
};
use cell_semantics::{SemanticActionDescriptor, SemanticName};
use std::{collections::BTreeMap, mem::size_of, sync::OnceLock};
struct SchemaSet {
    schemas: Vec<(ActionSchemaFlavor, ProjectDomainSchema)>,
    action_index: BTreeMap<SemanticName, usize>,
    retained: u64,
    raw_pin_schema: crate::pin_row_source::PinRowSchema<'static>,
}
static SCHEMAS: OnceLock<SchemaSet> = OnceLock::new();
fn invalid(s: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, s)
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("schema environment overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("schema environment overflow"))
}
pub(crate) fn layout(
    n: usize,
    k: usize,
    v: usize,
    max: usize,
) -> Result<SchemaMapLayout, &'static str> {
    let nodes = if n == 0 { 0 } else { 1 + (n - 1) / 5 } as u64;
    let bytes = nodes
        .checked_mul((11 * (k + v) + 12 * size_of::<usize>() + 256) as u64)
        .ok_or("schema map layout overflow")?;
    let levels = u64::from(usize::BITS - n.max(1).leading_zeros());
    let work = (n as u64)
        .checked_mul(levels)
        .and_then(|x| x.checked_mul(11))
        .and_then(|x| x.checked_mul(2 * (max.max(1) as u64)))
        .ok_or("schema map work overflow")?;
    Ok(SchemaMapLayout {
        native_bytes: bytes,
        work_units: work,
        temporary_bytes: 0,
    })
}
fn reserve(
    b: &mut dyn ProjectDomainPreparationBudget,
    c: SchemaPreparationCost,
) -> Result<(), ProjectCommandError> {
    b.reserve(c.work_units, c.staged_bytes, c.resident_bytes)
}
fn map_error(e: SchemaBuildError<ProjectCommandError>) -> ProjectCommandError {
    match e {
        SchemaBuildError::Reservation(error) => error,
        SchemaBuildError::Source(message) => invalid(message),
    }
}
fn build(
    budget: &mut dyn ProjectDomainPreparationBudget,
) -> Result<SchemaSet, ProjectCommandError> {
    let header = size_of::<SchemaSet>() as u64 + 64;
    budget.reserve(header, header, header)?;
    let mut schemas = Vec::new();
    let mut retained = header;
    // These are distinct public semantic protocol views, not node-type fees.
    for flavor in [
        ActionSchemaFlavor::Project,
        ActionSchemaFlavor::BehaviorBase,
        ActionSchemaFlavor::Behavior,
        ActionSchemaFlavor::Attachment,
        ActionSchemaFlavor::CurrentProject,
        ActionSchemaFlavor::Local,
        ActionSchemaFlavor::Types,
        ActionSchemaFlavor::Library,
    ] {
        let source = current_source(flavor);
        let measured =
            measure_action_schema(&source, &layout, |c| reserve(budget, c)).map_err(map_error)?;
        let metrics = measured.metrics();
        let schema =
            materialize_action_schema(measured, |c| reserve(budget, c)).map_err(map_error)?;
        let backing = add(
            mul(
                (schemas.len() + 1) as u64,
                4 * size_of::<(ActionSchemaFlavor, ProjectDomainSchema)>() as u64,
            )?,
            128,
        )?;
        budget.reserve(backing, backing, backing)?;
        retained = add(retained, add(metrics.native_bytes, backing)?)?;
        schemas.push((flavor, schema));
    }
    let behavior = &schemas
        .iter()
        .find(|(flavor, _)| *flavor == ActionSchemaFlavor::Behavior)
        .expect("declared schema view")
        .1;
    let mut action_index = BTreeMap::new();
    for (index, op) in behavior.operations.iter().enumerate() {
        let text = op.action.operation.as_str().len() as u64;
        let levels = u64::from(usize::BITS - (action_index.len() + 1).leading_zeros());
        let node = (11 * (size_of::<SemanticName>() + size_of::<usize>())
            + 12 * size_of::<usize>()
            + 256) as u64;
        let path = mul(2 * (levels + 1), node)?;
        let string = add(mul(text, 2)?, 32)?;
        budget.reserve(
            add(path, mul(text, 2 * (levels + 1))?)?,
            add(path, string)?,
            add(path, string)?,
        )?;
        retained = add(retained, add(path, string)?)?;
        action_index
            .entry(op.action.operation.clone())
            .or_insert(index);
    }
    let raw_pin_schema = crate::pin_row_source::prepare_pin_row_schema(
        &crate::pin_row_source::raw_action_schema(),
        &layout,
        |cost| reserve(budget, cost),
    )
    .map_err(|error| match error {
        crate::node_row_source::RowBuildError::Reservation(e) => e,
        _ => invalid("raw Pin schema preparation failed"),
    })?;
    Ok(SchemaSet {
        schemas,
        action_index,
        retained,
        raw_pin_schema,
    })
}
struct Utility;
impl ProjectDomainPreparationBudget for Utility {
    fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
        Ok(())
    }
}
fn utility() -> &'static SchemaSet {
    SCHEMAS.get_or_init(|| build(&mut Utility).expect("code-owned action schema"))
}
pub(crate) fn prepare(
    budget: &mut dyn ProjectDomainPreparationBudget,
) -> Result<(), ProjectCommandError> {
    if let Some(existing) = SCHEMAS.get() {
        budget.reserve(0, 0, existing.retained)?;
    } else {
        let value = build(budget)?;
        let _ = SCHEMAS.set(value);
    }
    Ok(())
}
pub(crate) fn require(
    flavor: ActionSchemaFlavor,
) -> Result<&'static ProjectDomainSchema, ProjectCommandError> {
    let set = SCHEMAS
        .get()
        .ok_or_else(|| invalid("action schema environment not prepared"))?;
    set.schemas
        .iter()
        .find(|(f, _)| *f == flavor)
        .map(|(_, s)| s)
        .ok_or_else(|| invalid("unknown prepared schema view"))
}
pub(crate) fn schema(flavor: ActionSchemaFlavor) -> &'static ProjectDomainSchema {
    utility()
        .schemas
        .iter()
        .find(|(f, _)| *f == flavor)
        .map(|(_, s)| s)
        .expect("declared schema flavor")
}
pub(crate) fn behavior_action(
    operation: &SemanticName,
) -> Option<&'static SemanticActionDescriptor> {
    let set = utility();
    let schema = set
        .schemas
        .iter()
        .find(|(f, _)| *f == ActionSchemaFlavor::Behavior)
        .map(|(_, s)| s)?;
    Some(&schema.operations[*set.action_index.get(operation)?].action)
}
pub(crate) fn retained() -> u64 {
    SCHEMAS.get().map_or(0, |s| s.retained)
}

pub(crate) fn raw_pin_schema() -> &'static crate::pin_row_source::PinRowSchema<'static> {
    &utility().raw_pin_schema
}
