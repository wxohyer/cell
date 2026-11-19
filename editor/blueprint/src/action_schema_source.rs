//! Action schema 的借用定义。计量与 owning emit 读取同一份描述，不先初始化 owning OnceLock。
use cell_project::{ProjectDomainOperation, ProjectDomainSchema};
use cell_semantics::{
    ActionRisk, SemanticActionDescriptor, SemanticName, SemanticParameter, SemanticValue,
    SemanticValueKind, SemanticValueSchema,
};
use serde::{
    Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq, SerializeStruct},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    mem::size_of,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SchemaSourceIdentity<'a> {
    pub namespace: &'a str,
    pub generation: u64,
    pub schema: u32,
    pub rules: u32,
}
#[derive(Clone, Copy)]
pub(crate) enum SchemaValueSource<'a> {
    Null,
    Bool(bool),
    Integer(i64),
    Number(f64),
    Text(&'a str),
    List(&'a [Self]),
    Object(&'a [(&'a str, Self)]),
}
/// 只借用实际描述。len/value 必须 O(1)，不得初始化 owning 缓存或构造临时值树。
mod sealed {
    pub trait AllowedValues {}
}
pub(crate) trait SchemaAllowedValues: sealed::AllowedValues + Sync {
    fn len(&self) -> usize;
    fn value(&self, index: usize) -> Option<SchemaValueSource<'_>>;
}
impl<const N: usize> sealed::AllowedValues for [SchemaValueSource<'_>; N] {}
impl<const N: usize> SchemaAllowedValues for [SchemaValueSource<'_>; N] {
    fn len(&self) -> usize {
        N
    }
    fn value(&self, index: usize) -> Option<SchemaValueSource<'_>> {
        self.get(index).copied()
    }
}
struct AllowedValues<'a>(&'a dyn SchemaAllowedValues);
impl Serialize for AllowedValues<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;
        for index in 0..self.0.len() {
            let value = self
                .0
                .value(index)
                .ok_or_else(|| serde::ser::Error::custom("missing schema allowed value"))?;
            sequence.serialize_element(&value)?;
        }
        sequence.end()
    }
}
#[derive(Clone, Copy)]
pub(crate) struct ValueSchemaSource<'a> {
    pub kind: Option<SemanticValueKind>,
    pub required: bool,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub allowed: &'a dyn SchemaAllowedValues,
    pub item: Option<&'a Self>,
}
impl<'a> ValueSchemaSource<'a> {
    pub const fn empty() -> Self {
        Self {
            kind: None,
            required: false,
            minimum: None,
            maximum: None,
            allowed: &[],
            item: None,
        }
    }
    pub const fn kind(kind: SemanticValueKind) -> Self {
        Self {
            kind: Some(kind),
            ..Self::empty()
        }
    }
}
#[derive(Clone, Copy)]
pub(crate) struct ParameterSource<'a> {
    pub name: &'a str,
    pub label: &'a str,
    pub description: Option<&'a str>,
    pub schema: ValueSchemaSource<'a>,
}
#[derive(Clone, Copy)]
pub(crate) struct ActionSource<'a> {
    pub operation: &'a str,
    pub label: &'a str,
    pub description: Option<&'a str>,
    pub parameters: &'a [ParameterSource<'a>],
    pub permission: Option<&'a str>,
    pub risk: ActionRisk,
    pub reversible: bool,
}
#[derive(Clone, Copy)]
pub(crate) struct OperationSource<'a> {
    pub target_kinds: &'a [&'a str],
    pub action: ActionSource<'a>,
}
#[derive(Clone, Copy)]
pub(crate) struct ActionSchemaSource<'a> {
    pub flavor: ActionSchemaFlavor,
    pub identity: SchemaSourceIdentity<'a>,
    pub domain: &'a str,
    pub segments: &'a [&'a [OperationSource<'a>]],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActionSchemaFlavor {
    Custom,
    Project,
    BehaviorBase,
    Behavior,
    Attachment,
    CurrentProject,
    Local,
    Types,
    Library,
}
impl<'a> ActionSchemaSource<'a> {
    fn transform(&self, mut operation: OperationSource<'a>) -> Option<OperationSource<'a>> {
        if self.flavor == ActionSchemaFlavor::CurrentProject
            && operation.action.operation == "behavior.remove"
        {
            return None;
        }
        if matches!(
            self.flavor,
            ActionSchemaFlavor::Attachment | ActionSchemaFlavor::CurrentProject
        ) {
            operation.target_kinds = match operation.action.operation {
                "behavior.remove" => &["behavior.attachment", "behavior.owner"],
                "behavior.slot_initial_set" | "behavior.slot_initial_remove" => {
                    &["behavior.slot_variable", "blueprint.variable"]
                }
                "behavior.resource_bind" | "behavior.local_bind" => {
                    &["behavior.slot_binding", "blueprint.binding"]
                }
                _ => operation.target_kinds,
            };
        }
        Some(operation)
    }
    fn operations(&self) -> impl Iterator<Item = OperationSource<'a>> + '_ {
        self.segments
            .iter()
            .flat_map(|segment| segment.iter())
            .copied()
            .filter_map(move |operation| self.transform(operation))
    }
    pub(crate) fn action(&self, operation: &str) -> Option<ActionSource<'a>> {
        self.operations()
            .find(|candidate| candidate.action.operation == operation)
            .map(|candidate| candidate.action)
    }
}
/// 原通用 map/set 布局算法的结果，输入全部来自真实 schema 容器。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SchemaMapLayout {
    pub native_bytes: u64,
    pub work_units: u64,
    pub temporary_bytes: u64,
}
pub(crate) trait SchemaContainerLayout {
    fn map(
        &self,
        entries: usize,
        key_inline: usize,
        value_inline: usize,
        max_key_bytes: usize,
    ) -> Result<SchemaMapLayout, &'static str>;
}
impl<F> SchemaContainerLayout for F
where
    F: Fn(usize, usize, usize, usize) -> Result<SchemaMapLayout, &'static str>,
{
    fn map(&self, n: usize, k: usize, v: usize, s: usize) -> Result<SchemaMapLayout, &'static str> {
        self(n, k, v, s)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SchemaPreparationCost {
    pub work_units: u64,
    pub staged_bytes: u64,
    pub resident_bytes: u64,
}
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SchemaBuildError<E> {
    Reservation(E),
    Source(&'static str),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ActionSchemaMetrics {
    pub source_rows: u64,
    pub operations: u64,
    pub parameters: u64,
    pub schemas: u64,
    pub values: u64,
    pub text_bytes: u64,
    pub json_bytes: u64,
    pub native_bytes: u64,
    pub work_units: u64,
    pub temporary_bytes: u64,
}
impl ActionSchemaMetrics {
    fn add(&mut self, other: Self) -> Result<(), &'static str> {
        macro_rules! add {($($f:ident),*)=>{$(self.$f=self.$f.checked_add(other.$f).ok_or("schema metric overflow")?;)*};}
        add!(
            source_rows,
            operations,
            parameters,
            schemas,
            values,
            text_bytes,
            json_bytes,
            native_bytes,
            work_units,
            temporary_bytes
        );
        Ok(())
    }
    fn text(&mut self, text: &str) -> Result<(), &'static str> {
        self.add(Self {
            text_bytes: text.len() as u64,
            native_bytes: text.len() as u64,
            work_units: text.len() as u64,
            ..Self::default()
        })
    }
    pub(crate) fn materialize_upper(self) -> Result<SchemaPreparationCost, &'static str> {
        // owning clone、SemanticName 校验、容器构造和临时错误文本均在这次原预算预留内。
        let work = self
            .work_units
            .checked_mul(3)
            .and_then(|v| {
                v.checked_add(self.json_bytes)
                    .and_then(|v| v.checked_add(self.native_bytes))
            })
            .ok_or("schema work overflow")?;
        let temporary = self
            .temporary_bytes
            .checked_add(
                self.text_bytes
                    .checked_mul(2)
                    .ok_or("schema temporary overflow")?,
            )
            .ok_or("schema temporary overflow")?;
        Ok(SchemaPreparationCost {
            work_units: work,
            staged_bytes: self
                .native_bytes
                .checked_add(temporary)
                .ok_or("schema stage overflow")?,
            resident_bytes: self.native_bytes,
        })
    }
}
/// 此对象只绑定借用来源与数字，不代表预算信用；materialize 仍调用原 reserve。
/// 保持来源借用直到 emit 结束，调用者不能在 measure/emit 之间替换描述。
pub(crate) struct MeasuredActionSchema<'s, 'a> {
    source: &'s ActionSchemaSource<'a>,
    metrics: ActionSchemaMetrics,
}
impl MeasuredActionSchema<'_, '_> {
    pub(crate) fn metrics(&self) -> ActionSchemaMetrics {
        self.metrics
    }
    pub(crate) fn identity(&self) -> SchemaSourceIdentity<'_> {
        self.source.identity
    }
}
struct Meter<'a, E, L, R> {
    layout: &'a L,
    reserve: &'a mut R,
    error: std::marker::PhantomData<E>,
}
impl<E, L: SchemaContainerLayout, R: FnMut(SchemaPreparationCost) -> Result<(), E>>
    Meter<'_, E, L, R>
{
    fn record<T>(&mut self) -> Result<(), SchemaBuildError<E>> {
        (self.reserve)(SchemaPreparationCost {
            work_units: size_of::<T>() as u64,
            ..Default::default()
        })
        .map_err(SchemaBuildError::Reservation)
    }
    fn map(
        &mut self,
        n: usize,
        k: usize,
        v: usize,
        key: usize,
    ) -> Result<SchemaMapLayout, SchemaBuildError<E>> {
        self.layout
            .map(n, k, v, key)
            .map_err(SchemaBuildError::Source)
    }
    fn value(
        &mut self,
        value: &SchemaValueSource<'_>,
    ) -> Result<ActionSchemaMetrics, SchemaBuildError<E>> {
        self.record::<SchemaValueSource<'_>>()?;
        let mut m = ActionSchemaMetrics {
            values: 1,
            work_units: 1,
            ..Default::default()
        };
        match value {
            SchemaValueSource::Text(t) => m.text(t).map_err(SchemaBuildError::Source)?,
            SchemaValueSource::List(values) => {
                m.native_bytes = (values.len() * size_of::<SemanticValue>()) as u64;
                for value in *values {
                    m.add(self.value(value)?)
                        .map_err(SchemaBuildError::Source)?;
                }
            }
            SchemaValueSource::Object(values) => {
                let mut max = 0;
                for (key, _) in *values {
                    self.record::<(&str, SchemaValueSource<'_>)>()?;
                    max = max.max(key.len());
                    m.text(key).map_err(SchemaBuildError::Source)?;
                }
                let map = self.map(
                    values.len(),
                    size_of::<SemanticName>(),
                    size_of::<SemanticValue>(),
                    max,
                )?;
                m.native_bytes += map.native_bytes;
                m.work_units += map.work_units;
                m.temporary_bytes += map.temporary_bytes;
                for (_, value) in *values {
                    m.add(self.value(value)?)
                        .map_err(SchemaBuildError::Source)?;
                }
            }
            _ => {}
        }
        Ok(m)
    }
    fn schema(
        &mut self,
        schema: &ValueSchemaSource<'_>,
    ) -> Result<ActionSchemaMetrics, SchemaBuildError<E>> {
        self.record::<ValueSchemaSource<'_>>()?;
        let mut m = ActionSchemaMetrics {
            schemas: 1,
            native_bytes: (schema.allowed.len() * size_of::<SemanticValue>()) as u64,
            work_units: 1,
            ..Default::default()
        };
        for index in 0..schema.allowed.len() {
            self.record::<SchemaValueSource<'_>>()?;
            let value = schema
                .allowed
                .value(index)
                .ok_or(SchemaBuildError::Source("missing schema allowed value"))?;
            m.add(self.value(&value)?)
                .map_err(SchemaBuildError::Source)?;
        }
        if let Some(item) = schema.item {
            m.native_bytes += size_of::<SemanticValueSchema>() as u64;
            m.add(self.schema(item)?)
                .map_err(SchemaBuildError::Source)?;
        }
        Ok(m)
    }
    fn action(
        &mut self,
        action: &ActionSource<'_>,
    ) -> Result<ActionSchemaMetrics, SchemaBuildError<E>> {
        self.record::<ActionSource<'_>>()?;
        let mut m = ActionSchemaMetrics {
            native_bytes: (size_of::<SemanticActionDescriptor>()
                + action.parameters.len() * size_of::<SemanticParameter>())
                as u64,
            parameters: action.parameters.len() as u64,
            work_units: 1,
            ..Default::default()
        };
        m.text(action.operation).map_err(SchemaBuildError::Source)?;
        m.text(action.label).map_err(SchemaBuildError::Source)?;
        if let Some(v) = action.description {
            m.text(v).map_err(SchemaBuildError::Source)?;
        }
        if let Some(v) = action.permission {
            m.text(v).map_err(SchemaBuildError::Source)?;
        }
        for parameter in action.parameters {
            self.record::<ParameterSource<'_>>()?;
            m.text(parameter.name).map_err(SchemaBuildError::Source)?;
            m.text(parameter.label).map_err(SchemaBuildError::Source)?;
            if let Some(v) = parameter.description {
                m.text(v).map_err(SchemaBuildError::Source)?;
            }
            m.add(self.schema(&parameter.schema)?)
                .map_err(SchemaBuildError::Source)?;
        }
        Ok(m)
    }
}
pub(crate) fn measure_action_schema<'s, 'a, E>(
    source: &'s ActionSchemaSource<'a>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<MeasuredActionSchema<'s, 'a>, SchemaBuildError<E>> {
    let mut meter = Meter {
        layout,
        reserve: &mut reserve,
        error: std::marker::PhantomData,
    };
    meter.record::<ActionSchemaSource<'_>>()?;
    let mut metrics = ActionSchemaMetrics {
        native_bytes: size_of::<ProjectDomainSchema>() as u64,
        ..Default::default()
    };
    metrics
        .text(source.domain)
        .map_err(SchemaBuildError::Source)?;
    for segment in source.segments {
        meter.record::<&[OperationSource<'_>]>()?;
        for raw in *segment {
            meter.record::<OperationSource<'_>>()?;
            metrics.source_rows = metrics
                .source_rows
                .checked_add(1)
                .ok_or(SchemaBuildError::Source("schema source count overflow"))?;
            metrics.work_units = metrics
                .work_units
                .checked_add(size_of::<OperationSource<'_>>() as u64)
                .ok_or(SchemaBuildError::Source("schema source work overflow"))?;
            let Some(operation) = source.transform(*raw) else {
                continue;
            };
            let mut row = meter.action(&operation.action)?;
            row.operations = 1;
            row.native_bytes += size_of::<ProjectDomainOperation>() as u64
                - size_of::<SemanticActionDescriptor>() as u64;
            let mut max = 0;
            for target in operation.target_kinds {
                meter.record::<&str>()?;
                max = max.max(target.len());
                row.text(target).map_err(SchemaBuildError::Source)?;
            }
            let map = meter.map(
                operation.target_kinds.len(),
                size_of::<SemanticName>(),
                size_of::<()>(),
                max,
            )?;
            row.native_bytes += map.native_bytes;
            row.work_units += map.work_units;
            row.temporary_bytes += map.temporary_bytes;
            metrics.add(row).map_err(SchemaBuildError::Source)?;
        }
    }
    // 通用 Rust 记录/容器布局与实际文本长度先覆盖 serializer 的字段和转义访问；
    // 随后同 source 的计数 writer 得出实际 JSON 字节，不产生 JSON buffer。
    let count_work = metrics
        .native_bytes
        .checked_mul(8)
        .and_then(|v| v.checked_add(metrics.text_bytes.checked_mul(6)?))
        .and_then(|v| v.checked_add(metrics.work_units))
        .ok_or(SchemaBuildError::Source("schema counting work overflow"))?;
    (meter.reserve)(SchemaPreparationCost {
        work_units: count_work,
        ..Default::default()
    })
    .map_err(SchemaBuildError::Reservation)?;
    metrics.json_bytes = count_json(source).map_err(SchemaBuildError::Source)?;
    Ok(MeasuredActionSchema { source, metrics })
}
/// 直接度量真实 affordance 描述，供 row projection 使用；不从 NodeData 尺寸推算。
pub(crate) fn measure_action<E>(
    action: &ActionSource<'_>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<ActionSchemaMetrics, SchemaBuildError<E>> {
    let mut meter = Meter {
        layout,
        reserve: &mut reserve,
        error: std::marker::PhantomData,
    };
    let mut metrics = meter.action(action)?;
    let count_work = metrics
        .native_bytes
        .checked_mul(8)
        .and_then(|v| v.checked_add(metrics.text_bytes.checked_mul(6)?))
        .and_then(|v| v.checked_add(metrics.work_units))
        .ok_or(SchemaBuildError::Source("action counting work overflow"))?;
    (meter.reserve)(SchemaPreparationCost {
        work_units: count_work,
        ..Default::default()
    })
    .map_err(SchemaBuildError::Reservation)?;
    metrics.json_bytes = count_json(action).map_err(SchemaBuildError::Source)?;
    Ok(metrics)
}
pub(crate) fn materialize_action_schema<E>(
    measured: MeasuredActionSchema<'_, '_>,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<ProjectDomainSchema, SchemaBuildError<E>> {
    reserve(
        measured
            .metrics
            .materialize_upper()
            .map_err(SchemaBuildError::Source)?,
    )
    .map_err(SchemaBuildError::Reservation)?;
    emit_schema(measured.source).map_err(SchemaBuildError::Source)
}
fn emit_schema(source: &ActionSchemaSource<'_>) -> Result<ProjectDomainSchema, &'static str> {
    let mut operations = Vec::with_capacity(source.operations().count());
    for operation in source.operations() {
        let mut targets = BTreeSet::new();
        for target in operation.target_kinds {
            targets.insert(emit_name(target)?);
        }
        operations.push(ProjectDomainOperation {
            target_kinds: targets,
            action: operation.action.emit()?,
        });
    }
    Ok(ProjectDomainSchema {
        schema_version: source.identity.schema,
        domain: emit_name(source.domain)?,
        operations,
    })
}
fn emit_name(value: &str) -> Result<SemanticName, &'static str> {
    SemanticName::new(value.to_owned()).map_err(|_| "invalid semantic name in action schema source")
}
impl ActionSource<'_> {
    pub(crate) fn emit(&self) -> Result<SemanticActionDescriptor, &'static str> {
        let mut parameters = Vec::with_capacity(self.parameters.len());
        for p in self.parameters {
            parameters.push(SemanticParameter {
                name: emit_name(p.name)?,
                label: p.label.to_owned(),
                description: p.description.map(str::to_owned),
                schema: p.schema.emit()?,
            });
        }
        Ok(SemanticActionDescriptor {
            operation: emit_name(self.operation)?,
            label: self.label.to_owned(),
            description: self.description.map(str::to_owned),
            parameters,
            permission: self.permission.map(emit_name).transpose()?,
            risk: self.risk,
            reversible: self.reversible,
        })
    }
}
impl ValueSchemaSource<'_> {
    fn emit(&self) -> Result<SemanticValueSchema, &'static str> {
        let mut allowed = Vec::with_capacity(self.allowed.len());
        for index in 0..self.allowed.len() {
            allowed.push(
                self.allowed
                    .value(index)
                    .ok_or("missing schema allowed value")?
                    .emit()?,
            );
        }
        Ok(SemanticValueSchema {
            kind: self.kind,
            required: self.required,
            minimum: self.minimum,
            maximum: self.maximum,
            allowed,
            item: self.item.map(|v| v.emit().map(Box::new)).transpose()?,
        })
    }
}
impl SchemaValueSource<'_> {
    fn emit(&self) -> Result<SemanticValue, &'static str> {
        Ok(match self {
            Self::Null => SemanticValue::Null,
            Self::Bool(v) => SemanticValue::Bool(*v),
            Self::Integer(v) => SemanticValue::Integer(*v),
            Self::Number(v) => SemanticValue::Number(*v),
            Self::Text(v) => SemanticValue::Text((*v).to_owned()),
            Self::List(values) => {
                let mut result = Vec::with_capacity(values.len());
                for value in *values {
                    result.push(value.emit()?);
                }
                SemanticValue::List(result)
            }
            Self::Object(values) => {
                let mut result = BTreeMap::new();
                for (key, value) in *values {
                    result.insert(emit_name(key)?, value.emit()?);
                }
                SemanticValue::Object(result)
            }
        })
    }
}
struct CountWriter(u64);
impl Write for CountWriter {
    fn write(&mut self, value: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_add(value.len() as u64)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::Other))?;
        Ok(value.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn count_json(value: &impl Serialize) -> Result<u64, &'static str> {
    let mut out = CountWriter(0);
    serde_json::to_writer(&mut out, value).map_err(|_| "action schema JSON counting failed")?;
    Ok(out.0)
}
struct FlattenOperations<'s, 'a>(&'s ActionSchemaSource<'a>);
impl Serialize for FlattenOperations<'_, '_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(None)?;
        for operation in self.0.operations() {
            seq.serialize_element(&operation)?;
        }
        seq.end()
    }
}
impl Serialize for ActionSchemaSource<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut value = s.serialize_struct("ProjectDomainSchema", 3)?;
        value.serialize_field("schema_version", &self.identity.schema)?;
        value.serialize_field("domain", self.domain)?;
        value.serialize_field("operations", &FlattenOperations(self))?;
        value.end()
    }
}
impl Serialize for OperationSource<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut value = s.serialize_struct("ProjectDomainOperation", 2)?;
        value.serialize_field("target_kinds", self.target_kinds)?;
        value.serialize_field("action", &self.action)?;
        value.end()
    }
}
impl Serialize for ActionSource<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut value = s.serialize_struct("SemanticActionDescriptor", 7)?;
        value.serialize_field("operation", self.operation)?;
        value.serialize_field("label", self.label)?;
        value.serialize_field("description", &self.description)?;
        value.serialize_field("parameters", self.parameters)?;
        value.serialize_field("permission", &self.permission)?;
        value.serialize_field("risk", &self.risk)?;
        value.serialize_field("reversible", &self.reversible)?;
        value.end()
    }
}
impl Serialize for ParameterSource<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut value = s.serialize_struct("SemanticParameter", 4)?;
        value.serialize_field("name", self.name)?;
        value.serialize_field("label", self.label)?;
        value.serialize_field("description", &self.description)?;
        value.serialize_field("schema", &self.schema)?;
        value.end()
    }
}
impl Serialize for ValueSchemaSource<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut value = s.serialize_struct("SemanticValueSchema", 6)?;
        value.serialize_field("kind", &self.kind)?;
        value.serialize_field("required", &self.required)?;
        value.serialize_field("minimum", &self.minimum)?;
        value.serialize_field("maximum", &self.maximum)?;
        value.serialize_field("allowed", &AllowedValues(self.allowed))?;
        value.serialize_field("item", &self.item)?;
        value.end()
    }
}
struct SourceObject<'a>(&'a [(&'a str, SchemaValueSource<'a>)]);
impl Serialize for SourceObject<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (key, value) in self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}
impl Serialize for SchemaValueSource<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let has_value = !matches!(self, Self::Null);
        let mut v = s.serialize_struct("SemanticValue", if has_value { 2 } else { 1 })?;
        v.serialize_field(
            "kind",
            match self {
                Self::Null => "null",
                Self::Bool(_) => "bool",
                Self::Integer(_) => "integer",
                Self::Number(_) => "number",
                Self::Text(_) => "text",
                Self::List(_) => "list",
                Self::Object(_) => "object",
            },
        )?;
        match self {
            Self::Null => {}
            Self::Bool(x) => v.serialize_field("value", x)?,
            Self::Integer(x) => v.serialize_field("value", x)?,
            Self::Number(x) => v.serialize_field("value", x)?,
            Self::Text(x) => v.serialize_field("value", x)?,
            Self::List(x) => v.serialize_field("value", x)?,
            Self::Object(x) => v.serialize_field("value", &SourceObject(x))?,
        }
        v.end()
    }
}

// 下列描述是正式 schema 数据，不是费用表。原 owning factory 接同一 source 后删除重复定义。
const EMPTY_ALLOWED: [SchemaValueSource<'static>; 0] = [];
const REF_SCHEMA: ValueSchemaSource<'static> =
    ValueSchemaSource::kind(SemanticValueKind::Reference);
const OBJECT_SCHEMA: ValueSchemaSource<'static> =
    ValueSchemaSource::kind(SemanticValueKind::Object);
const NUMBER_SCHEMA: ValueSchemaSource<'static> = ValueSchemaSource {
    minimum: Some(-1e7),
    maximum: Some(1e7),
    ..ValueSchemaSource::kind(SemanticValueKind::Number)
};
const POINT_SCHEMA: ValueSchemaSource<'static> = ValueSchemaSource {
    item: Some(&NUMBER_SCHEMA),
    ..ValueSchemaSource::kind(SemanticValueKind::List)
};
pub(crate) const fn blueprint_node_kind(template: crate::NodeTemplate) -> &'static str {
    match template {
        crate::NodeTemplate::BeginPlay => "blueprint.event.begin_play",
        crate::NodeTemplate::FunctionEntry => "blueprint.function.entry",
        crate::NodeTemplate::LibraryCall => "blueprint.library.call",
        crate::NodeTemplate::Branch => "blueprint.flow.branch",
        crate::NodeTemplate::Boolean => "blueprint.data.boolean",
        crate::NodeTemplate::Integer => "blueprint.data.integer",
        crate::NodeTemplate::Float => "blueprint.data.float",
        crate::NodeTemplate::String => "blueprint.data.string",
        crate::NodeTemplate::Text => "blueprint.data.text",
        crate::NodeTemplate::Name => "blueprint.data.name",
        crate::NodeTemplate::Color => "blueprint.data.color",
        crate::NodeTemplate::Vector => "blueprint.data.vector",
        crate::NodeTemplate::Object => "blueprint.data.object",
        crate::NodeTemplate::Add => "blueprint.math.add",
        crate::NodeTemplate::Multiply => "blueprint.math.multiply",
        crate::NodeTemplate::PrintString => "blueprint.output.print_string",
        crate::NodeTemplate::Delay => "blueprint.flow.delay",
        crate::NodeTemplate::FormatText => "blueprint.text.format",
        crate::NodeTemplate::Append => "blueprint.text.append",
        crate::NodeTemplate::ArrayMake => "blueprint.collection.array_make",
        crate::NodeTemplate::ArrayGet => "blueprint.collection.array_get",
        crate::NodeTemplate::ArraySet => "blueprint.collection.array_set",
        crate::NodeTemplate::StructMake => "blueprint.collection.struct_make",
        crate::NodeTemplate::StructGet => "blueprint.collection.struct_get",
        crate::NodeTemplate::StructSet => "blueprint.collection.struct_set",
        crate::NodeTemplate::EnumConst => "blueprint.collection.enum_const",
        crate::NodeTemplate::EnumIs => "blueprint.collection.enum_is",
        crate::NodeTemplate::ForEach => "blueprint.collection.for_each",
        crate::NodeTemplate::GetLocal => "blueprint.program.get_local",
        crate::NodeTemplate::SetLocal => "blueprint.program.set_local",
        crate::NodeTemplate::GetVariable => "blueprint.program.get_variable",
        crate::NodeTemplate::SetVariable => "blueprint.program.set_variable",
        crate::NodeTemplate::SelfValue => "blueprint.program.self_value",
        crate::NodeTemplate::OwnerValue => "blueprint.program.owner_value",
        crate::NodeTemplate::EventParameter => "blueprint.program.event_parameter",
        crate::NodeTemplate::Convert => "blueprint.program.convert",
        crate::NodeTemplate::Compare => "blueprint.program.compare",
        crate::NodeTemplate::Subtract => "blueprint.program.subtract",
        crate::NodeTemplate::Divide => "blueprint.program.divide",
        crate::NodeTemplate::Not => "blueprint.program.not",
        crate::NodeTemplate::EmitEvent => "blueprint.program.emit_event",
        crate::NodeTemplate::WaitEvent => "blueprint.program.wait_event",
        crate::NodeTemplate::Yield => "blueprint.program.yield",
        crate::NodeTemplate::GetBinding => "blueprint.program.get_binding",
        crate::NodeTemplate::HostQuery => "blueprint.program.host_query",
        crate::NodeTemplate::HostCommand => "blueprint.program.host_command",
        crate::NodeTemplate::HostTask => "blueprint.program.host_task",
        crate::NodeTemplate::CallFunction => "blueprint.program.call_function",
        crate::NodeTemplate::CallTask => "blueprint.program.call_task",
        crate::NodeTemplate::Return => "blueprint.program.return",
        crate::NodeTemplate::PublicCall => "blueprint.public.call",
        crate::NodeTemplate::GetPublicProperty => "blueprint.public.get_property",
        crate::NodeTemplate::SetPublicProperty => "blueprint.public.set_property",
        crate::NodeTemplate::SubscribePublicSignal => "blueprint.public.subscribe",
    }
}
struct NodeKindValues;
impl sealed::AllowedValues for NodeKindValues {}
impl SchemaAllowedValues for NodeKindValues {
    fn len(&self) -> usize {
        crate::NodeTemplate::ALL.len()
    }
    fn value(&self, index: usize) -> Option<SchemaValueSource<'_>> {
        crate::NodeTemplate::ALL
            .get(index)
            .map(|template| SchemaValueSource::Text(blueprint_node_kind(*template)))
    }
}
static NODE_KIND_VALUES: NodeKindValues = NodeKindValues;
const RAW_ACTIONS: &[ActionSource<'static>] = &[
    ActionSource {
        operation: "blueprint.organize",
        label: "整理蓝图",
        description: None,
        parameters: &[ParameterSource {
            name: "blueprint.organization",
            label: "显示操作",
            description: None,
            schema: ValueSchemaSource {
                kind: Some(SemanticValueKind::Text),
                required: true,
                minimum: None,
                maximum: None,
                allowed: &EMPTY_ALLOWED,
                item: None,
            },
        }],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "behavior.function_extract",
        label: "提取函数",
        description: None,
        parameters: &[
            ParameterSource {
                name: "behavior.nodes",
                label: "选中节点",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::List),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "behavior.name",
                label: "函数名",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "behavior.task",
                label: "异步任务",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Bool),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "behavior.pure",
                label: "纯函数",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Bool),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.node_create",
        label: "添加节点",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.node_kind",
                label: "节点类型",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_x",
                label: "X",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: false,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_y",
                label: "Y",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: false,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.node_explain",
        label: "解释节点",
        description: None,
        parameters: &[],
        permission: Some("blueprint.inspect"),
        risk: ActionRisk::ReadOnly,
        reversible: false,
    },
    ActionSource {
        operation: "blueprint.node_move",
        label: "移动节点",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.position_x",
                label: "X",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_y",
                label: "Y",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.node_clone",
        label: "复制节点",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.position_x",
                label: "X",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_y",
                label: "Y",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.library_call_create",
        label: "创建函数库节点",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.library_spec",
                label: "函数库描述",
                description: Some(
                    "Complete validated LibrarySpec JSON; at most 1 MiB. Retained author metadata never supplies an executable implementation.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.callable_ref",
                label: "精确函数引用",
                description: Some(
                    "ExactCallableRef JSON, at most 4096 bytes; must match the supplied library.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.package_source",
                label: "精确函数包来源",
                description: Some(
                    "Optional LibraryPackageSource JSON (project, asset, revision), at most 512 bytes; Project authorizes the exact descriptor. Omitted WASM source retains a non-executable placeholder.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: false,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_x",
                label: "X",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_y",
                label: "Y",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.library_error_mode",
        label: "设置函数库业务错误模式",
        description: Some(
            "A declared-error compute Task or exact sync Number error Function can capture business errors. ABI/source/budget/cancellation failures still propagate. Existing Pin identities are retained; disconnect all added flow/error output wires before disabling capture.",
        ),
        parameters: &[ParameterSource {
            name: "blueprint.error_mode",
            label: "业务错误模式",
            description: None,
            schema: ValueSchemaSource {
                kind: Some(SemanticValueKind::Text),
                required: true,
                minimum: None,
                maximum: None,
                allowed: &[
                    SchemaValueSource::Text("propagate"),
                    SchemaValueSource::Text("capture_business"),
                ],
                item: None,
            },
        }],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.library_call_rebind",
        label: "重绑定精确函数包来源",
        description: Some(
            "Atomically rebind every node using the selected node's import. Restore requires the original exact implementation; compatible upgrade preserves every used function specification, NodeId, PinId, override and connection. Interface changes require a separate explicit migration plan. Project validates the exact target descriptor and frozen old baseline.",
        ),
        parameters: &[
            ParameterSource {
                name: "blueprint.previous_callable_ref",
                label: "预期旧函数引用 JSON",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.previous_package_source",
                label: "预期旧来源 JSON 或 null",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.package_source",
                label: "目标精确包来源 JSON",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.rebind_mode",
                label: "重绑定方式",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &[
                        SchemaValueSource::Text("restore_exact"),
                        SchemaValueSource::Text("compatible_upgrade"),
                    ],
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.property_set",
        label: "修改属性",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.property_name",
                label: "属性",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.property_value",
                label: "值",
                description: Some(
                    "For blueprint.library_input/library_parameter use exactly {library.field: typed PortId/FieldId text, library.value: exact scalar, typed behavior AuthorValue object, or Null to reset}. Field identity must belong to this function. For blueprint.library_context use Null, exactly {library.binding: existing LocalTarget BindingId text}, or exactly {library.import: existing UI Resource public Number Property ImportId text}; the owning definition and host validate the complete retained declaration.",
                ),
                schema: ValueSchemaSource {
                    kind: None,
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.node_delete",
        label: "删除节点",
        description: None,
        parameters: &[],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.nodes_move",
        label: "移动选中节点",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.nodes",
                label: "节点",
                description: Some("1..=4096 current node references in this document"),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::List),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: Some(&REF_SCHEMA),
                },
            },
            ParameterSource {
                name: "blueprint.positions",
                label: "目标坐标",
                description: Some(
                    "One [x,y] author position for each node reference; all targets validated before mutation",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::List),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: Some(&POINT_SCHEMA),
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.nodes_delete",
        label: "删除选中节点",
        description: None,
        parameters: &[ParameterSource {
            name: "blueprint.nodes",
            label: "节点",
            description: Some("1..=4096 current node references in this document"),
            schema: ValueSchemaSource {
                kind: Some(SemanticValueKind::List),
                required: true,
                minimum: None,
                maximum: None,
                allowed: &EMPTY_ALLOWED,
                item: Some(&REF_SCHEMA),
            },
        }],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.nodes_duplicate",
        label: "生成选中节点副本",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.nodes",
                label: "节点",
                description: Some("1..=4096 current node references in this document"),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::List),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: Some(&REF_SCHEMA),
                },
            },
            ParameterSource {
                name: "blueprint.offset_x",
                label: "X 偏移",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.offset_y",
                label: "Y 偏移",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.fragment_paste",
        label: "粘贴蓝图片段",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.payload",
                label: "蓝图片段",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.offset_x",
                label: "X 偏移",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.offset_y",
                label: "Y 偏移",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.pin_disconnect",
        label: "断开全部连接",
        description: None,
        parameters: &[],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.pin_connect",
        label: "连接到输入",
        description: Some(
            "Exec/Flow inputs accept multiple incoming wires. Each Exec/Flow output has one continuation: reconnecting replaces only that output's old wire. Data inputs accept one value: reconnecting replaces only that input's old wire; data outputs may fan out. Duplicate wires are idempotent. No implicit parallel fork or barrier/join is created.",
        ),
        parameters: &[ParameterSource {
            name: "blueprint.target_pin",
            label: "目标 Pin",
            description: None,
            schema: ValueSchemaSource {
                kind: Some(SemanticValueKind::Reference),
                required: true,
                minimum: None,
                maximum: None,
                allowed: &EMPTY_ALLOWED,
                item: None,
            },
        }],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
];
const PROPERTY_NAMES: &[SchemaValueSource<'static>; 23] = &[
    SchemaValueSource::Text("blueprint.title"),
    SchemaValueSource::Text("blueprint.enabled"),
    SchemaValueSource::Text("blueprint.value"),
    SchemaValueSource::Text("blueprint.text"),
    SchemaValueSource::Text("blueprint.print_to_screen"),
    SchemaValueSource::Text("blueprint.print_to_log"),
    SchemaValueSource::Text("blueprint.duration"),
    SchemaValueSource::Text("blueprint.text_color"),
    SchemaValueSource::Text("blueprint.key"),
    SchemaValueSource::Text("blueprint.arguments"),
    SchemaValueSource::Text("blueprint.symbol"),
    SchemaValueSource::Text("blueprint.host_signature"),
    SchemaValueSource::Text("blueprint.conversion_type"),
    SchemaValueSource::Text("blueprint.comparison"),
    SchemaValueSource::Text("blueprint.receiver_event"),
    SchemaValueSource::Text("blueprint.collection_type"),
    SchemaValueSource::Text("blueprint.collection_field"),
    SchemaValueSource::Text("blueprint.collection_variant"),
    SchemaValueSource::Text("blueprint.collection_body"),
    SchemaValueSource::Text("blueprint.collection_count"),
    SchemaValueSource::Text("blueprint.library_input"),
    SchemaValueSource::Text("blueprint.library_parameter"),
    SchemaValueSource::Text("blueprint.library_context"),
];
const PROJECT_CREATE_PARAMS: &[ParameterSource<'static>] = &[
    ParameterSource {
        schema: ValueSchemaSource {
            allowed: &NODE_KIND_VALUES,
            ..RAW_ACTIONS[2].parameters[0].schema
        },
        ..RAW_ACTIONS[2].parameters[0]
    },
    RAW_ACTIONS[2].parameters[1],
    RAW_ACTIONS[2].parameters[2],
];
const PROJECT_PROPERTY_PARAMS: &[ParameterSource<'static>] = &[
    ParameterSource {
        schema: ValueSchemaSource {
            allowed: PROPERTY_NAMES,
            ..RAW_ACTIONS[9].parameters[0].schema
        },
        ..RAW_ACTIONS[9].parameters[0]
    },
    RAW_ACTIONS[9].parameters[1],
];
const fn project_action(
    mut action: ActionSource<'static>,
    parameters: &'static [ParameterSource<'static>],
) -> ActionSource<'static> {
    action.permission = Some("project.domain.edit");
    if action.description.is_none() {
        action.description = Some(
            "Current document references are required; node/port existence, template property types and graph validity are checked during preparation.",
        );
    }
    action.parameters = parameters;
    action
}
const PROJECT_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[6], RAW_ACTIONS[6].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[8], RAW_ACTIONS[8].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[7], RAW_ACTIONS[7].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[1], RAW_ACTIONS[1].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[0], RAW_ACTIONS[0].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[2], PROJECT_CREATE_PARAMS),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[11], RAW_ACTIONS[11].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[12], RAW_ACTIONS[12].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[13], RAW_ACTIONS[13].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[14], RAW_ACTIONS[14].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[4], RAW_ACTIONS[4].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[5], RAW_ACTIONS[5].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[9], PROJECT_PROPERTY_PARAMS),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[10], RAW_ACTIONS[10].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.pin"],
        action: project_action(RAW_ACTIONS[16], RAW_ACTIONS[16].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.pin"],
        action: project_action(RAW_ACTIONS[15], RAW_ACTIONS[15].parameters),
    },
];
const BEHAVIOR_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.host_node_create",
            label: "behavior.host_node_create",
            description: Some(
                "UI getters optionally reuse behavior.binding (complete current local BindingRef) and behavior.source_node (complete same-graph GetBinding NodeRef; requires binding). A simultaneous behavior.target must identify exactly that binding target. Reuse adds only one query and edge; missing/foreign/private targets are rejected. Optional finite position_x/y must be supplied together. Original target-only and generic host node calls remain supported.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.operation",
                    label: "behavior.operation",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.transform_component",
                    label: "behavior.transform_component",
                    description: Some(
                        "Only scene.set_transform: preserve the other runtime components using GetTransform; requires behavior.target owner-local Entity. Omit for a full transform node.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("translation"),
                            SchemaValueSource::Text("rotation_euler_degrees"),
                            SchemaValueSource::Text("scale"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.target",
                    label: "behavior.target",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.binding",
                    label: "behavior.binding",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.source_node",
                    label: "behavior.source_node",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "blueprint.position_x",
                    label: "blueprint.position_x",
                    description: Some(
                        "Finite canvas X; supply together with Y, absolute value <= 1000000",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Number),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "blueprint.position_y",
                    label: "blueprint.position_y",
                    description: Some(
                        "Finite canvas Y; supply together with X, absolute value <= 1000000",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Number),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["behavior.owner"],
        action: ActionSource {
            operation: "behavior.ensure",
            label: "behavior.ensure",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.function_create",
            label: "behavior.function_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.outputs",
                    label: "behavior.outputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.pure",
                    label: "behavior.pure",
                    description: Some("Pure Function, forbidden for Task"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Bool),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.visibility",
                    label: "behavior.visibility",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.task_create",
            label: "behavior.task_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.outputs",
                    label: "behavior.outputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.pure",
                    label: "behavior.pure",
                    description: Some("Pure Function, forbidden for Task"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Bool),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.visibility",
                    label: "behavior.visibility",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["behavior.owner"],
        action: ActionSource {
            operation: "behavior.remove",
            label: "behavior.remove",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.local_reference_create",
            label: "behavior.local_reference_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.target",
                    label: "behavior.target",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "blueprint.position_x",
                    label: "blueprint.position_x",
                    description: Some("Finite canvas X coordinate"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Number),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "blueprint.position_y",
                    label: "blueprint.position_y",
                    description: Some("Finite canvas Y coordinate"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Number),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.import_create",
            label: "behavior.import_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.binding",
                    label: "behavior.binding",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.signature",
                    label: "behavior.signature",
                    description: Some(
                        "Candidate signature: behavior.project/asset/definition/export typed Text IDs, behavior.kind property/command/function/event/task, behavior.inputs/outputs up to256 List of {behavior.id:PortId Text,behavior.name:Text,behavior.type:scalar Text or tagged nominal Object}, behavior.declaration_source optional complete project/asset/definition/pinned_revision, behavior.required_types trusted type contract List. Exact trusted source is validated at prepare/apply/save/reopen; this is not authority.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Object),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.import"],
        action: ActionSource {
            operation: "behavior.import_refresh",
            label: "behavior.import_refresh",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.signature",
                label: "behavior.signature",
                description: Some(
                    "Exact candidate signature, verified against the currently authorized source; connected stale pins require removal before refresh.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Object),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.import"],
        action: ActionSource {
            operation: "behavior.import_remove",
            label: "behavior.import_remove",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["behavior.owner"],
        action: ActionSource {
            operation: "behavior.event_handler_ensure",
            label: "behavior.event_handler_ensure",
            description: Some(
                "Exactly one of behavior.host_event Text or behavior.event complete declared Event Reference is required. Host-event targets are validated by actual host capabilities; custom event references forbid behavior.target. Ensures one handler atomically; existing matching handler retains identity.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.host_event",
                    label: "behavior.host_event",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.target",
                    label: "behavior.target",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.event",
                    label: "behavior.event",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["behavior.owner"],
        action: ActionSource {
            operation: "behavior.event_handler_bind",
            label: "behavior.event_handler_bind",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.host_event",
                    label: "behavior.host_event",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.target",
                    label: "behavior.target",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.handler",
                    label: "behavior.handler",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.event",
                    label: "behavior.event",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.entry",
                    label: "behavior.entry",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.graph_create",
            label: "behavior.graph_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.name",
                label: "behavior.name",
                description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.graph_rename",
            label: "behavior.graph_rename",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.name",
                label: "behavior.name",
                description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.graph_delete",
            label: "behavior.graph_delete",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.variable_create",
            label: "behavior.variable_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.type",
                    label: "behavior.type",
                    description: Some(
                        "Scalar protocol name, or exact named/imported type value from authorized query. One tagged type is authority; no separate type_ref.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.value",
                    label: "behavior.value",
                    description: Some(
                        "Object keys behavior.kind and behavior.value: kind=boolean/integer/number/string/text/name/color/vector/binding/none/array/struct/enum; compound value Object has behavior.type (tagged named/imported type), array behavior.items List, struct behavior.fields List of {behavior.id:FieldId Text,behavior.value:nested AuthorValue}, enum behavior.variant:VariantId Text; bounded depth32/nodes16384; no nested Binding; value=Bool/Integer/Number/Text/4-number List/3-number List/typed BindingId Text/Null, respectively. Unknown keys and incompatible types are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Object),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.variable"],
        action: ActionSource {
            operation: "behavior.variable_set",
            label: "behavior.variable_set",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.type",
                    label: "behavior.type",
                    description: Some(
                        "Scalar protocol name, or exact named/imported type value from authorized query. One tagged type is authority; no separate type_ref.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.value",
                    label: "behavior.value",
                    description: Some(
                        "Object keys behavior.kind and behavior.value: kind=boolean/integer/number/string/text/name/color/vector/binding/none/array/struct/enum; compound value Object has behavior.type (tagged named/imported type), array behavior.items List, struct behavior.fields List of {behavior.id:FieldId Text,behavior.value:nested AuthorValue}, enum behavior.variant:VariantId Text; bounded depth32/nodes16384; no nested Binding; value=Bool/Integer/Number/Text/4-number List/3-number List/typed BindingId Text/Null, respectively. Unknown keys and incompatible types are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Object),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.variable"],
        action: ActionSource {
            operation: "behavior.variable_delete",
            label: "behavior.variable_delete",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.variable"],
        action: ActionSource {
            operation: "behavior.slot_initial_set",
            label: "behavior.slot_initial_set",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.value",
                label: "behavior.value",
                description: Some(
                    "Object keys behavior.kind and behavior.value: kind=boolean/integer/number/string/text/name/color/vector/binding/none/array/struct/enum; compound value Object has behavior.type (tagged named/imported type), array behavior.items List, struct behavior.fields List of {behavior.id:FieldId Text,behavior.value:nested AuthorValue}, enum behavior.variant:VariantId Text; bounded depth32/nodes16384; no nested Binding; value=Bool/Integer/Number/Text/4-number List/3-number List/typed BindingId Text/Null, respectively. Unknown keys and incompatible types are rejected.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Object),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.variable"],
        action: ActionSource {
            operation: "behavior.slot_initial_remove",
            label: "behavior.slot_initial_remove",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.event_create",
            label: "behavior.event_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.event"],
        action: ActionSource {
            operation: "behavior.event_set",
            label: "behavior.event_set",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.event"],
        action: ActionSource {
            operation: "behavior.event_delete",
            label: "behavior.event_delete",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.interface_create",
            label: "behavior.interface_create",
            description: Some(
                "Property example: kind=property, variable=<complete VariableRef>, mode=read_write; omit both ports to let the server assign stable value input/output. read_only has one output only. interface_set with an explicit mode completes an existing empty Property in one transaction; explicit ports are never silently rewritten. Query behavior.public_signature (full Project/OwnerAsset/Definition/Export/Port identity) or behavior.public_reason before import. Command/Event/Function shape rules are in behavior.kind description. Function outputs need a matching Return. Incomplete interfaces remain saveable, query reports NotReady.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.pure",
                    label: "behavior.pure",
                    description: Some(
                        "Function only: data-demand call without external effects or suspension",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Bool),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.visibility",
                    label: "behavior.visibility",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.mode",
                    label: "behavior.mode",
                    description: Some(
                        "Property only. read_only generates one value output; read_write generates distinct value input/output of the bound variable type. New create defaults read_write only when a real variable is linked and neither inputs nor outputs argument was supplied. Explicit interface_set mode repairs an empty Property; it never overwrites explicit ports.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("read_only"),
                            SchemaValueSource::Text("read_write"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.kind",
                    label: "behavior.kind",
                    description: Some(
                        "Property: link behavior.variable, exactly one output and optional matching input; mode can generate canonical fresh PortIds. Command: graph, optional input, no public output. Function: graph, optional input/output and matching Return. Event: link behavior.event; inputs match declared parameters, outputs empty. Function/Task support up to 256 stable typed inputs/outputs. Read behavior.public_signature or behavior.public_reason from Project query; never guess PortIds.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("property"),
                            SchemaValueSource::Text("command"),
                            SchemaValueSource::Text("event"),
                            SchemaValueSource::Text("function"),
                            SchemaValueSource::Text("task"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.outputs",
                    label: "behavior.outputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.graph",
                    label: "behavior.graph",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.variable",
                    label: "behavior.variable",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.event",
                    label: "behavior.event",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.interface"],
        action: ActionSource {
            operation: "behavior.interface_set",
            label: "behavior.interface_set",
            description: Some(
                "Property example: kind=property, variable=<complete VariableRef>, mode=read_write; omit both ports to let the server assign stable value input/output. read_only has one output only. interface_set with an explicit mode completes an existing empty Property in one transaction; explicit ports are never silently rewritten. Query behavior.public_signature (full Project/OwnerAsset/Definition/Export/Port identity) or behavior.public_reason before import. Command/Event/Function shape rules are in behavior.kind description. Function outputs need a matching Return. Incomplete interfaces remain saveable, query reports NotReady.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.pure",
                    label: "behavior.pure",
                    description: Some(
                        "Function only: data-demand call without external effects or suspension",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Bool),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.visibility",
                    label: "behavior.visibility",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.mode",
                    label: "behavior.mode",
                    description: Some(
                        "Property only. read_only generates one value output; read_write generates distinct value input/output of the bound variable type. New create defaults read_write only when a real variable is linked and neither inputs nor outputs argument was supplied. Explicit interface_set mode repairs an empty Property; it never overwrites explicit ports.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("read_only"),
                            SchemaValueSource::Text("read_write"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.kind",
                    label: "behavior.kind",
                    description: Some(
                        "Property: link behavior.variable, exactly one output and optional matching input; mode can generate canonical fresh PortIds. Command: graph, optional input, no public output. Function: graph, optional input/output and matching Return. Event: link behavior.event; inputs match declared parameters, outputs empty. Function/Task support up to 256 stable typed inputs/outputs. Read behavior.public_signature or behavior.public_reason from Project query; never guess PortIds.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("property"),
                            SchemaValueSource::Text("command"),
                            SchemaValueSource::Text("event"),
                            SchemaValueSource::Text("function"),
                            SchemaValueSource::Text("task"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.outputs",
                    label: "behavior.outputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.graph",
                    label: "behavior.graph",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.variable",
                    label: "behavior.variable",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.event",
                    label: "behavior.event",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.interface"],
        action: ActionSource {
            operation: "behavior.interface_delete",
            label: "behavior.interface_delete",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.binding_create",
            label: "behavior.binding_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.kind",
                    label: "behavior.kind",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("resource"),
                            SchemaValueSource::Text("local_target"),
                        ],
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.binding"],
        action: ActionSource {
            operation: "behavior.binding_remove",
            label: "behavior.binding_remove",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.binding"],
        action: ActionSource {
            operation: "behavior.resource_bind",
            label: "behavior.resource_bind",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.resource",
                label: "behavior.resource",
                description: Some(
                    "Object {behavior.asset:typed AssetId Text,behavior.expected_kind:Text?,behavior.pinned_revision:typed AssetRevisionId Text?}; kinds binary/blueprint/ui/scene/prefab/animation/model/material/texture/cell.effect/gaussian-splat. Project verifies exact revision ownership and authorization.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Object),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.binding"],
        action: ActionSource {
            operation: "behavior.local_bind",
            label: "behavior.local_bind",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.target",
                label: "behavior.target",
                description: Some(
                    "Complete live owner-local SemanticRef validated by the registered host",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Reference),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.handler"],
        action: ActionSource {
            operation: "behavior.handler_remove",
            label: "behavior.handler_remove",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.graph_actions",
            label: "批量构造当前图",
            description: Some(
                "One original Project command, one complete current graph. 1..1024 ordinary node/property/wire action intents; local aliases resolve only current nodes/Pins in this graph. No GraphData, NodeData, document bytes or nested batches. Arguments bounded to 256 KiB by confirmed source scope.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.actions",
                    label: "动作",
                    description: Some(
                        "List of operation/arguments, optional complete target or local node alias, optional newly-created node alias",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.aliases",
                    label: "现有节点别名",
                    description: Some(
                        "Optional list of alias/complete current node Reference pairs",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
];
const LOCAL_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.local_create",
            description: Some(
                "Lexical variable in one graph only; each invocation frame resets its validated literal default. Binding and runtime references are forbidden.",
            ),
            ..BEHAVIOR_OPERATIONS[14].action
        },
    },
    OperationSource {
        target_kinds: &["blueprint.local"],
        action: ActionSource {
            operation: "behavior.local_set",
            description: Some(
                "Lexical variable in one graph only; each invocation frame resets its validated literal default. Binding and runtime references are forbidden.",
            ),
            ..BEHAVIOR_OPERATIONS[15].action
        },
    },
    OperationSource {
        target_kinds: &["blueprint.local"],
        action: ActionSource {
            operation: "behavior.local_delete",
            description: Some(
                "Lexical variable in one graph only; each invocation frame resets its validated literal default. Binding and runtime references are forbidden.",
            ),
            ..BEHAVIOR_OPERATIONS[16].action
        },
    },
];
const TYPE_PARAMETERS: &[ParameterSource<'static>] = &[
    ParameterSource {
        name: "behavior.name",
        label: "behavior.name",
        description: Some("Bounded unique type name"),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::Text),
            required: true,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.kind",
        label: "behavior.kind",
        description: Some("array, struct, or enum"),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::Text),
            required: true,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.element",
        label: "behavior.element",
        description: Some(
            "Array element: scalar protocol name or named type value from trusted query; only local references in a type table",
        ),
        schema: ValueSchemaSource {
            kind: None,
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.max_items",
        label: "behavior.max_items",
        description: Some("Array capacity 1..4096"),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::Integer),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.fields",
        label: "behavior.fields",
        description: Some(
            "Struct fields <=256. Object {behavior.name,behavior.type,behavior.field?:complete field Ref}. Existing field references preserve ID; omitted field allocates a fresh object.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::List),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.variants",
        label: "behavior.variants",
        description: Some(
            "Enum tags <=256. Object {behavior.name,behavior.variant?:complete variant Ref}; no payload.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::List),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
];
const TYPE_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.type_create",
            label: "behavior.type_create",
            description: Some(
                "Project transaction; recursive types, foreign table fields and stale references are rejected. Changing used signatures requires explicit rebind.",
            ),
            parameters: TYPE_PARAMETERS,
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.type"],
        action: ActionSource {
            operation: "behavior.type_set",
            label: "behavior.type_set",
            description: Some(
                "Project transaction; recursive types, foreign table fields and stale references are rejected. Changing used signatures requires explicit rebind.",
            ),
            parameters: TYPE_PARAMETERS,
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.type"],
        action: ActionSource {
            operation: "behavior.type_delete",
            label: "behavior.type_delete",
            description: Some(
                "Project transaction; recursive types, foreign table fields and stale references are rejected. Changing used signatures requires explicit rebind.",
            ),
            parameters: &[],
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
];
const LIBRARY_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.library_host_set",
            label: "behavior.library_host_set",
            description: Some(
                "One author transaction for abstract typed categories; no actual Widget/entity is owned by a Library. Removing referenced contracts is rejected.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.kind",
                label: "behavior.kind",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &[
                        SchemaValueSource::Text("utility"),
                        SchemaValueSource::Text("blueprint"),
                        SchemaValueSource::Text("ui"),
                        SchemaValueSource::Text("scene"),
                        SchemaValueSource::Text("prefab"),
                    ],
                    item: None,
                },
            }],
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.library_requirement_create",
            label: "behavior.library_requirement_create",
            description: Some(
                "One author transaction for abstract typed categories; no actual Widget/entity is owned by a Library. Removing referenced contracts is rejected.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: None,
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.kind",
                    label: "behavior.kind",
                    description: None,
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("resource"),
                            SchemaValueSource::Text("local_target"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.category",
                    label: "behavior.category",
                    description: None,
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("ui_instance"),
                            SchemaValueSource::Text("ui_widget"),
                            SchemaValueSource::Text("scene_instance"),
                            SchemaValueSource::Text("prefab_instance"),
                            SchemaValueSource::Text("entity"),
                            SchemaValueSource::Text("component"),
                            SchemaValueSource::Text("animator"),
                            SchemaValueSource::Text("blueprint"),
                            SchemaValueSource::Text("blueprint_library"),
                            SchemaValueSource::Text("ui"),
                            SchemaValueSource::Text("scene"),
                            SchemaValueSource::Text("prefab"),
                            SchemaValueSource::Text("model"),
                            SchemaValueSource::Text("material"),
                            SchemaValueSource::Text("texture"),
                            SchemaValueSource::Text("animation"),
                            SchemaValueSource::Text("effect"),
                            SchemaValueSource::Text("gaussian"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.resource",
                    label: "behavior.resource",
                    description: None,
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Object),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.binding"],
        action: ActionSource {
            operation: "behavior.library_requirement_remove",
            label: "behavior.library_requirement_remove",
            description: Some(
                "One author transaction for abstract typed categories; no actual Widget/entity is owned by a Library. Removing referenced contracts is rejected.",
            ),
            parameters: &[],
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
];
const SOURCE_PARAMETERS: &[ParameterSource<'static>] = &[
    BEHAVIOR_OPERATIONS[27].action.parameters[0],
    ParameterSource {
        name: "behavior.definition",
        label: "Library definition",
        description: Some("Complete actual Library definition reference"),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::Reference),
            required: true,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.rebind",
        label: "behavior.rebind",
        description: Some(
            "Explicitly replace a previous different code declaration and allocate a fresh SlotId; otherwise only same-code declaration preserves its slot.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::Bool),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.targets",
        label: "behavior.targets",
        description: Some(
            "Up to4096 rows {behavior.binding:complete selected Library binding Ref,behavior.target:complete actual host local Ref}; unique bindings.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::List),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.resources",
        label: "behavior.resources",
        description: Some(
            "Rows {behavior.binding:complete selected Library binding Ref,behavior.resource:typed resource Object}; unique bindings.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::List),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.initial_values",
        label: "behavior.initial_values",
        description: Some(
            "Rows {behavior.variable:complete selected Library variable Ref,behavior.value:typed AuthorValue}; unique variable references.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::List),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
];
const ATTACHMENT_EXTRA_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["behavior.attachment"],
        action: ActionSource {
            operation: "behavior.extract_shared",
            label: "提取共享蓝图库",
            description: Some(
                "Project ExtractDomainArtifact only: atomically create one real Library and replace this Inline attachment with its exact Shared source. Ordinary ApplySemanticAction is rejected.",
            ),
            parameters: &[],
            ..BEHAVIOR_OPERATIONS[27].action
        },
    },
    OperationSource {
        target_kinds: &["behavior.owner", "behavior.attachment"],
        action: ActionSource {
            operation: "behavior.source_set",
            description: Some(
                "Select an authorized exact/current Blueprint Library; behavior.definition is its complete Definition SemanticRef. Existing slot configuration is preserved and must validate against the selected definition. No signature/body cache is accepted.",
            ),
            parameters: SOURCE_PARAMETERS,
            ..BEHAVIOR_OPERATIONS[27].action
        },
    },
];

/// 仅纯 utility/协议展示候选使用。正式 Project 环境必须 measure + materialize。
pub(crate) fn utility_schema(flavor: ActionSchemaFlavor) -> ProjectDomainSchema {
    emit_schema(&current_source(flavor)).expect("built-in borrowed action schema is valid")
}
pub(crate) fn raw_action_source(operation: &str) -> Option<ActionSource<'static>> {
    RAW_ACTIONS
        .iter()
        .find(|action| action.operation == operation)
        .copied()
}

// Prepared row schemas compare each immutable operation group's exact storage.
// A const slice may be promoted independently at different/inlined call sites;
// equal declarations therefore do not imply equal addresses. Store each view's
// slice values in one static allocation before exposing them to those guards.
// These are borrowed declarations only: no owning schema or heap cache is built.
static PROJECT_SEGMENTS: [&[OperationSource<'static>]; 1] = [PROJECT_OPERATIONS];
static BEHAVIOR_BASE_SEGMENTS: [&[OperationSource<'static>]; 2] =
    [PROJECT_OPERATIONS, BEHAVIOR_OPERATIONS];
static BEHAVIOR_SEGMENTS: [&[OperationSource<'static>]; 4] = [
    PROJECT_OPERATIONS,
    BEHAVIOR_OPERATIONS,
    LOCAL_OPERATIONS,
    TYPE_OPERATIONS,
];
static ATTACHMENT_SEGMENTS: [&[OperationSource<'static>]; 5] = [
    PROJECT_OPERATIONS,
    BEHAVIOR_OPERATIONS,
    LOCAL_OPERATIONS,
    TYPE_OPERATIONS,
    ATTACHMENT_EXTRA_OPERATIONS,
];
static CURRENT_PROJECT_SEGMENTS: [&[OperationSource<'static>]; 5] = [
    PROJECT_OPERATIONS,
    BEHAVIOR_OPERATIONS,
    LOCAL_OPERATIONS,
    TYPE_OPERATIONS,
    ATTACHMENT_EXTRA_OPERATIONS,
];
static LOCAL_SEGMENTS: [&[OperationSource<'static>]; 1] = [LOCAL_OPERATIONS];
static TYPE_SEGMENTS: [&[OperationSource<'static>]; 1] = [TYPE_OPERATIONS];
static LIBRARY_SEGMENTS: [&[OperationSource<'static>]; 1] = [LIBRARY_OPERATIONS];

pub(crate) fn current_source(flavor: ActionSchemaFlavor) -> ActionSchemaSource<'static> {
    let (namespace, domain, segments): (&str, &str, &[&[OperationSource<'static>]]) = match flavor {
        ActionSchemaFlavor::Project => (
            "cell.blueprint.actions.project",
            "cell.blueprint",
            &PROJECT_SEGMENTS,
        ),
        ActionSchemaFlavor::BehaviorBase => (
            "cell.blueprint.actions.behavior-base",
            "cell.blueprint",
            &BEHAVIOR_BASE_SEGMENTS,
        ),
        ActionSchemaFlavor::Behavior => (
            "cell.blueprint.actions.behavior",
            "cell.blueprint",
            &BEHAVIOR_SEGMENTS,
        ),
        ActionSchemaFlavor::Attachment => (
            "cell.blueprint.actions.attachment",
            "cell.blueprint",
            &ATTACHMENT_SEGMENTS,
        ),
        ActionSchemaFlavor::CurrentProject => (
            "cell.blueprint.actions.current-project",
            "cell.blueprint",
            &CURRENT_PROJECT_SEGMENTS,
        ),
        ActionSchemaFlavor::Local => (
            "cell.blueprint.actions.local",
            "cell.blueprint",
            &LOCAL_SEGMENTS,
        ),
        ActionSchemaFlavor::Types => (
            "cell.blueprint.actions.types",
            "cell.blueprint",
            &TYPE_SEGMENTS,
        ),
        ActionSchemaFlavor::Library => (
            "cell.blueprint.actions.library",
            "cell.blueprint_library",
            &LIBRARY_SEGMENTS,
        ),
        ActionSchemaFlavor::Custom => ("cell.blueprint.actions.custom", "cell.blueprint", &[]),
    };
    ActionSchemaSource {
        flavor,
        identity: SchemaSourceIdentity {
            namespace,
            generation: 1,
            schema: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            rules: 1,
        },
        domain,
        segments,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[inline(never)]
    fn source_at_first_call_site(flavor: ActionSchemaFlavor) -> ActionSchemaSource<'static> {
        current_source(flavor)
    }
    #[inline(never)]
    fn source_at_second_call_site(flavor: ActionSchemaFlavor) -> ActionSchemaSource<'static> {
        current_source(flavor)
    }

    #[test]
    fn current_schema_source_storage_is_stable_across_call_sites() {
        for flavor in [
            ActionSchemaFlavor::Project,
            ActionSchemaFlavor::BehaviorBase,
            ActionSchemaFlavor::Behavior,
            ActionSchemaFlavor::Attachment,
            ActionSchemaFlavor::CurrentProject,
            ActionSchemaFlavor::Local,
            ActionSchemaFlavor::Types,
            ActionSchemaFlavor::Library,
            ActionSchemaFlavor::Custom,
        ] {
            let first = source_at_first_call_site(flavor);
            for _ in 0..8 {
                let next = source_at_second_call_site(flavor);
                assert_eq!(first.identity, next.identity, "{flavor:?}");
                assert_eq!(first.flavor, next.flavor);
                assert_eq!(first.domain, next.domain);
                assert_eq!(first.segments.len(), next.segments.len());
                if !first.segments.is_empty() {
                    assert!(
                        std::ptr::eq(first.segments, next.segments),
                        "{flavor:?} must use the same static group inventory"
                    );
                }
                for (left, right) in first.segments.iter().zip(next.segments) {
                    assert!(
                        std::ptr::eq(*left, *right),
                        "{flavor:?} changed an operation group's storage"
                    );
                }
            }
        }
    }

    fn layout(n: usize, k: usize, v: usize, max: usize) -> Result<SchemaMapLayout, &'static str> {
        // 测试提供通用 BTree 节点上界；生产接原统一布局实现。
        Ok(SchemaMapLayout {
            native_bytes: (n * (16 + 11 * (k + v) + 12 * size_of::<usize>())) as u64,
            work_units: (n * (max + 1) * 8) as u64,
            temporary_bytes: 0,
        })
    }
    fn measure(source: &ActionSchemaSource<'_>) -> ActionSchemaMetrics {
        measure_action_schema(source, &layout, |_| Ok::<_, ()>(()))
            .unwrap()
            .metrics()
    }
    fn prepared(source: &ActionSchemaSource<'_>) -> ProjectDomainSchema {
        let measured = measure_action_schema(source, &layout, |_| Ok::<_, ()>(())).unwrap();
        materialize_action_schema(measured, |_| Ok::<_, ()>(())).unwrap()
    }
    #[test]
    fn borrowed_current_descriptions_match_original_utility_factories() {
        // 迁移时在旧 getter 尚未替换的窗口独立执行；不作为正式环境预付证明。
        for (flavor, old) in [
            (
                ActionSchemaFlavor::Project,
                crate::semantics::project_operation_schema(),
            ),
            (
                ActionSchemaFlavor::BehaviorBase,
                crate::behavior::behavior_operation_schema_base_ref().clone(),
            ),
            (
                ActionSchemaFlavor::Behavior,
                crate::behavior::behavior_operation_schema(),
            ),
            (ActionSchemaFlavor::Local, crate::local_authoring::schema()),
            (ActionSchemaFlavor::Types, crate::type_authoring::schema()),
            (
                ActionSchemaFlavor::Library,
                crate::library_authoring::schema(),
            ),
            (
                ActionSchemaFlavor::Attachment,
                crate::attachment_authoring::attachment_operation_schema(),
            ),
        ] {
            let source = current_source(flavor);
            let actual = prepared(&source);
            assert_eq!(actual, old, "{flavor:?}");
            assert_eq!(
                measure(&source).json_bytes,
                serde_json::to_vec(&actual).unwrap().len() as u64
            );
        }
        let source = current_source(ActionSchemaFlavor::CurrentProject);
        let mut old = crate::attachment_authoring::attachment_operation_schema();
        old.operations
            .retain(|op| op.action.operation.as_str() != "behavior.remove");
        assert_eq!(prepared(&source), old);
    }
    #[test]
    fn labels_and_nested_constraints_change_the_measured_real_schema() {
        let number = ValueSchemaSource {
            minimum: Some(-7.),
            maximum: Some(12.),
            ..ValueSchemaSource::kind(SemanticValueKind::Number)
        };
        let list = ValueSchemaSource {
            item: Some(&number),
            ..ValueSchemaSource::kind(SemanticValueKind::List)
        };
        let values = [SchemaValueSource::Object(&[(
            "test.key",
            SchemaValueSource::List(&[
                SchemaValueSource::Null,
                SchemaValueSource::Bool(true),
                SchemaValueSource::Integer(-9),
                SchemaValueSource::Number(1.25),
                SchemaValueSource::Text("引号\"与换行\n"),
            ]),
        )])];
        let parameters = [ParameterSource {
            name: "test.value",
            label: "值",
            description: Some("current type contract"),
            schema: ValueSchemaSource {
                allowed: &values,
                item: Some(&list),
                ..ValueSchemaSource::empty()
            },
        }];
        let operation = OperationSource {
            target_kinds: &["test.node"],
            action: ActionSource {
                operation: "test.edit",
                label: "Edit",
                description: None,
                parameters: &parameters,
                permission: None,
                risk: ActionRisk::Reversible,
                reversible: true,
            },
        };
        let operations = [operation];
        let segments = [operations.as_slice()];
        let source = ActionSchemaSource {
            flavor: ActionSchemaFlavor::Custom,
            identity: SchemaSourceIdentity {
                namespace: "test.schema",
                generation: 1,
                schema: 1,
                rules: 1,
            },
            domain: "test.domain",
            segments: &segments,
        };
        let metrics = measure(&source);
        let actual = prepared(&source);
        assert_eq!(
            metrics.json_bytes,
            serde_json::to_vec(&actual).unwrap().len() as u64
        );
        assert!(
            metrics.native_bytes
                >= (size_of::<ProjectDomainSchema>()
                    + size_of::<ProjectDomainOperation>()
                    + size_of::<SemanticParameter>()) as u64
        );
        let wide_label = "更长的实际界面字段".repeat(700);
        let changed = [OperationSource {
            action: ActionSource {
                label: &wide_label,
                ..operation.action
            },
            ..operation
        }];
        let changed_segments = [changed.as_slice()];
        let changed_source = ActionSchemaSource {
            segments: &changed_segments,
            ..source
        };
        let changed_metrics = measure(&changed_source);
        assert_eq!(
            changed_metrics.native_bytes - metrics.native_bytes,
            wide_label.len() as u64 - operation.action.label.len() as u64
        );
        assert_eq!(
            prepared(&changed_source).operations[0].action.label,
            wide_label
        );
    }
    struct CountingValues {
        reads: AtomicUsize,
    }
    impl sealed::AllowedValues for CountingValues {}
    impl SchemaAllowedValues for CountingValues {
        fn len(&self) -> usize {
            1
        }
        fn value(&self, index: usize) -> Option<SchemaValueSource<'_>> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            (index == 0).then_some(SchemaValueSource::Text("actual declaration"))
        }
    }
    #[test]
    fn reservation_errors_are_preserved_before_measure_scan_and_first_owning_emit() {
        let values = CountingValues {
            reads: AtomicUsize::new(0),
        };
        let parameters = [ParameterSource {
            name: "test.value",
            label: "Value",
            description: None,
            schema: ValueSchemaSource {
                allowed: &values,
                ..ValueSchemaSource::empty()
            },
        }];
        let operations = [OperationSource {
            target_kinds: &["test.node"],
            action: ActionSource {
                operation: "test.edit",
                label: "Edit",
                description: None,
                parameters: &parameters,
                permission: None,
                risk: ActionRisk::Reversible,
                reversible: true,
            },
        }];
        let segments = [operations.as_slice()];
        let source = ActionSchemaSource {
            flavor: ActionSchemaFlavor::Custom,
            identity: SchemaSourceIdentity {
                namespace: "test.schema",
                generation: 1,
                schema: 1,
                rules: 1,
            },
            domain: "test.domain",
            segments: &segments,
        };
        let result = measure_action_schema(&source, &layout, |_| Err(91u16));
        assert!(matches!(result, Err(SchemaBuildError::Reservation(91))));
        assert_eq!(values.reads.load(Ordering::Relaxed), 0);
        let measured = measure_action_schema(&source, &layout, |_| Ok::<_, u16>(())).unwrap();
        let reads = values.reads.load(Ordering::Relaxed);
        let result = materialize_action_schema(measured, |_| Err(92u16));
        assert!(matches!(result, Err(SchemaBuildError::Reservation(92))));
        assert_eq!(values.reads.load(Ordering::Relaxed), reads);
    }
    #[test]
    fn row_affordance_cost_comes_from_actual_action_labels_parameters_and_choices() {
        let source = current_source(ActionSchemaFlavor::Behavior);
        let action = source.action("blueprint.property_set").unwrap();
        let before = measure_action(&action, &layout, |_| Ok::<_, ()>(())).unwrap();
        let changed = ActionSource {
            description: Some("new contract text which must be included in the actual row"),
            ..action
        };
        let after = measure_action(&changed, &layout, |_| Ok::<_, ()>(())).unwrap();
        assert_ne!(before.native_bytes, after.native_bytes);
        assert_eq!(
            after.json_bytes,
            serde_json::to_vec(&changed.emit().unwrap()).unwrap().len() as u64
        );
        assert_eq!(
            source.action("behavior.local_create").unwrap().label,
            "behavior.variable_create"
        );
        assert!(
            source.action("blueprint.node_create").unwrap().parameters[0]
                .schema
                .allowed
                .len()
                > 0
        );
    }
    #[test]
    fn source_flavors_keep_attachment_targets_and_current_project_remove_policy() {
        let attachment = current_source(ActionSchemaFlavor::Attachment);
        assert_eq!(
            attachment
                .action("behavior.source_set")
                .unwrap()
                .parameters
                .len(),
            6
        );
        assert!(
            attachment
                .operations()
                .find(|op| op.action.operation == "behavior.remove")
                .unwrap()
                .target_kinds
                .contains(&"behavior.attachment")
        );
        let current = current_source(ActionSchemaFlavor::CurrentProject);
        assert!(current.action("behavior.remove").is_none());
        let library = current_source(ActionSchemaFlavor::Library);
        assert_eq!(library.domain, "cell.blueprint_library");
        assert!(library.action("blueprint.property_set").is_none());
    }
}
