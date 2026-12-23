//! 动作 Schema 的容量计量、序列化输出与物化构筑实现。

use super::*;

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
}
pub(super) struct Meter<'a, E, L, R> {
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
pub(super) fn emit_schema(source: &ActionSchemaSource<'_>) -> Result<ProjectDomainSchema, &'static str> {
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
pub(super) fn emit_name(value: &str) -> Result<SemanticName, &'static str> {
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
pub(super) struct CountWriter(u64);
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
pub(super) fn count_json(value: &impl Serialize) -> Result<u64, &'static str> {
    let mut out = CountWriter(0);
    serde_json::to_writer(&mut out, value).map_err(|_| "action schema JSON counting failed")?;
    Ok(out.0)
}
pub(super) struct FlattenOperations<'s, 'a>(&'s ActionSchemaSource<'a>);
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
pub(super) struct SourceObject<'a>(&'a [(&'a str, SchemaValueSource<'a>)]);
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
                Self::Bool(_) => "boolean",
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
