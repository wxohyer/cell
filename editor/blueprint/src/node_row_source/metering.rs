//! 节点行 JSON 字节计量、属性预算评估、实体化构建与语义发射。

use super::*;

pub(super) struct Count(u64);
impl Write for Count {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| std::io::Error::other("node row count overflow"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
pub(super) fn json_count(value: &(impl Serialize + ?Sized)) -> Result<u64, &'static str> {
    let mut count = Count(0);
    serde_json::to_writer(&mut count, value).map_err(|_| "node row JSON counting failed")?;
    Ok(count.0)
}
pub(super) struct DisplaySource<T>(T);
impl<T: fmt::Display> Serialize for DisplaySource<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}
impl Serialize for RefPath {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}
#[derive(Serialize)]
pub(super) struct IdentitySource {
    pub(super) identity: &'static str,
    pub(super) document: CellId,
    pub(super) path: DisplaySource<RefPath>,
}
impl Serialize for RefSource {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut row = serializer.serialize_struct("SemanticRef", 2)?;
        row.serialize_field("kind", self.kind())?;
        row.serialize_field(
            "identity",
            &IdentitySource {
                identity: "document_path",
                document: self.document,
                path: DisplaySource(RefPath(self.target)),
            },
        )?;
        row.end()
    }
}
#[derive(Serialize)]
pub(super) struct RelationSource {
    pub(super) kind: &'static str,
    pub(super) source: RefSource,
    pub(super) target: RefSource,
    pub(super) label: Option<&'static str>,
}
#[derive(Serialize)]
pub(super) struct OriginSource {
    pub(super) source_kind: &'static str,
    pub(super) document: Option<CellId>,
    pub(super) path: Option<DisplaySource<RefPath>>,
    pub(super) span: Option<cell_semantics::SemanticSourceSpan>,
}
pub(super) fn path_len(target: RefTarget) -> Result<u64, &'static str> {
    struct FormatCount(u64);
    impl fmt::Write for FormatCount {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            self.0 = self.0.checked_add(text.len() as u64).ok_or(fmt::Error)?;
            Ok(())
        }
    }
    let mut count = FormatCount(0);
    write!(&mut count, "{}", RefPath(target)).map_err(|_| "node row path count failed")?;
    Ok(count.0)
}
pub(super) fn string_native(len: u64) -> Result<u64, &'static str> {
    add(mul(len, 2)?, 32)
}
pub(super) fn value_envelope(kind: &str, bytes: u64) -> Result<u64, &'static str> {
    // Adjacent-tag serde representation of SemanticValue.
    add(
        add("{\"kind\":\"\",\"value\":}".len() as u64, kind.len() as u64)?,
        bytes,
    )
}
pub(super) fn property_envelope(value: u64, mutable: bool) -> Result<u64, &'static str> {
    add(
        "{\"value\":,\"mutable\":,\"sensitive\":false}".len() as u64,
        add(value, json_count(&mutable)?)?,
    )
}
#[derive(Clone, Copy, Default)]
pub(super) struct ValueMetrics {
    pub(super) native: u64,
    pub(super) compact: u64,
    pub(super) work: u64,
    pub(super) temporary: u64,
}
#[derive(Clone, Copy, Default)]
pub(super) struct SchemaEffects {
    pub(super) native: RowExpression,
    pub(super) compact: RowExpression,
    pub(super) measurement_work: RowExpression,
    pub(super) property_work: RowExpression,
    pub(super) eligibility_lookups: u64,
}
impl SchemaEffects {
    pub(super) fn text(&mut self, variable: RowVariable, property: bool) -> Result<(), &'static str> {
        self.native = self
            .native
            .checked_add(RowExpression::variable(variable, 2))?;
        self.compact = self
            .compact
            .checked_add(RowExpression::variable(variable, 6))?;
        self.measurement_work = self
            .measurement_work
            .checked_add(RowExpression::variable(variable, 8))?;
        if property {
            self.property_work = self
                .property_work
                .checked_add(RowExpression::variable(variable, 1))?;
        }
        Ok(())
    }
    pub(super) fn opaque(&mut self) -> Result<(), &'static str> {
        self.native = self
            .native
            .checked_add(RowExpression::variable(RowVariable::PropertyCanonical, 2))?;
        self.compact = self
            .compact
            .checked_add(RowExpression::variable(RowVariable::PropertyCanonical, 2))?;
        self.measurement_work = self
            .measurement_work
            .checked_add(RowExpression::variable(RowVariable::RecordCanonical, 16))?;
        self.property_work = self
            .property_work
            .checked_add(RowExpression::variable(RowVariable::PropertyCanonical, 16))?;
        Ok(())
    }
}
pub(super) struct Meter<'a, L, F> {
    pub(super) layout: &'a L,
    pub(super) reserve: &'a mut F,
    pub(super) record_upper: u64,
    pub(super) shape_only: bool,
    pub(super) schema_walk: bool,
    pub(super) effects: SchemaEffects,
    pub(super) planned_work: u64,
    pub(super) planned_stage: u64,
}
impl<L: SchemaContainerLayout, E, F: FnMut(SchemaPreparationCost) -> Result<(), E>>
    Meter<'_, L, F>
{
    pub(super) fn pay(&mut self, work_units: u64, staged_bytes: u64) -> Result<(), RowBuildError<E>> {
        (self.reserve)(SchemaPreparationCost {
            work_units,
            staged_bytes,
            resident_bytes: 0,
        })
        .map_err(RowBuildError::Reservation)
    }
    pub(super) fn text(&mut self, text: &str) -> Result<ValueMetrics, RowBuildError<E>> {
        let work = mul(text.len() as u64, 8).map_err(RowBuildError::Source)?;
        if self.shape_only {
            self.pay(size_of::<&str>() as u64, 0)?;
            self.planned_work = add(self.planned_work, work).map_err(RowBuildError::Source)?;
            self.planned_stage = add(self.planned_stage, 72).map_err(RowBuildError::Source)?;
        } else {
            self.pay(work, 72)?;
        }
        Ok(ValueMetrics {
            native: string_native(text.len() as u64).map_err(RowBuildError::Source)?,
            compact: if self.shape_only {
                add(mul(text.len() as u64, 6).map_err(RowBuildError::Source)?, 2)
                    .map_err(RowBuildError::Source)?
            } else {
                json_count(text).map_err(RowBuildError::Source)?
            },
            work: text.len() as u64,
            temporary: 72,
        })
    }
    pub(super) fn record_text(
        &mut self,
        text: &str,
        variable: RowVariable,
        property: bool,
    ) -> Result<ValueMetrics, RowBuildError<E>> {
        if !self.schema_walk {
            return self.text(text);
        }
        self.pay(size_of::<&str>() as u64, 0)?;
        self.effects
            .text(variable, property)
            .map_err(RowBuildError::Source)?;
        self.planned_stage = add(self.planned_stage, 72).map_err(RowBuildError::Source)?;
        Ok(ValueMetrics {
            native: 32,
            compact: 2,
            work: 0,
            temporary: 72,
        })
    }
    pub(super) fn reference(&mut self, reference: RefSource) -> Result<ValueMetrics, RowBuildError<E>> {
        // Typed IDs are inline fixed-width values; formatting streams directly
        // to a counter. The actual path width then determines owning allocation.
        self.pay((size_of::<RefSource>() * 16) as u64, 0)?;
        let path = path_len(reference.target).map_err(RowBuildError::Source)?;
        let kind = self.text(reference.kind())?;
        Ok(ValueMetrics {
            native: add(
                size_of::<SemanticRef>() as u64 + 64,
                add(
                    kind.native,
                    string_native(path).map_err(RowBuildError::Source)?,
                )
                .map_err(RowBuildError::Source)?,
            )
            .map_err(RowBuildError::Source)?,
            compact: json_count(&reference).map_err(RowBuildError::Source)?,
            work: add(kind.work, path).map_err(RowBuildError::Source)?,
            temporary: kind.temporary,
        })
    }
    pub(super) fn value(&mut self, value: ValueSource<'_>) -> Result<ValueMetrics, RowBuildError<E>> {
        self.pay(size_of::<ValueSource<'_>>() as u64, 0)?;
        let mut result = ValueMetrics {
            native: size_of::<SemanticValue>() as u64,
            ..Default::default()
        };
        match value {
            ValueSource::Null => result.compact = "{\"kind\":\"null\"}".len() as u64,
            ValueSource::Bool(v) => {
                result.compact = value_envelope(
                    "boolean",
                    if self.schema_walk {
                        5
                    } else {
                        json_count(&v).map_err(RowBuildError::Source)?
                    },
                )
                .map_err(RowBuildError::Source)?
            }
            ValueSource::Integer(v) => {
                result.compact = value_envelope(
                    "integer",
                    if self.schema_walk {
                        20
                    } else {
                        json_count(&v).map_err(RowBuildError::Source)?
                    },
                )
                .map_err(RowBuildError::Source)?
            }
            ValueSource::Number(v) => {
                result.compact = value_envelope(
                    "number",
                    if self.schema_walk {
                        24
                    } else {
                        json_count(&v).map_err(RowBuildError::Source)?
                    },
                )
                .map_err(RowBuildError::Source)?
            }
            ValueSource::Text(text) => {
                let text = self.text(text)?;
                result.native = add(result.native, text.native).map_err(RowBuildError::Source)?;
                result.compact =
                    value_envelope("text", text.compact).map_err(RowBuildError::Source)?;
                result.work = text.work;
                result.temporary = text.temporary;
            }
            ValueSource::TitleText(text) | ValueSource::PropertyText(text) => {
                let variable = if matches!(value, ValueSource::TitleText(_)) {
                    RowVariable::TitleUtf8
                } else {
                    RowVariable::PropertyUtf8
                };
                let text = self.record_text(text, variable, true)?;
                result.native = add(result.native, text.native).map_err(RowBuildError::Source)?;
                result.compact =
                    value_envelope("text", text.compact).map_err(RowBuildError::Source)?;
                result.work = text.work;
                result.temporary = text.temporary;
            }
            ValueSource::Reference(reference) => {
                let reference = self.reference(reference)?;
                result.native =
                    add(result.native, reference.native).map_err(RowBuildError::Source)?;
                result.compact = value_envelope("reference", reference.compact)
                    .map_err(RowBuildError::Source)?;
                result.work = reference.work;
                result.temporary = reference.temporary;
            }
            ValueSource::List(values) => {
                result.native = add(
                    result.native,
                    add(
                        mul(values.len() as u64, (4 * size_of::<SemanticValue>()) as u64)
                            .map_err(RowBuildError::Source)?,
                        128,
                    )
                    .map_err(RowBuildError::Source)?,
                )
                .map_err(RowBuildError::Source)?;
                let mut compact =
                    add(2, values.len().saturating_sub(1) as u64).map_err(RowBuildError::Source)?;
                for index in 0..values.len() {
                    self.pay(size_of::<ValueSource<'_>>() as u64, 0)?;
                    let child = self.value(values[index])?;
                    result.native =
                        add(result.native, child.native).map_err(RowBuildError::Source)?;
                    compact = add(compact, child.compact).map_err(RowBuildError::Source)?;
                    result.work = add(result.work, child.work).map_err(RowBuildError::Source)?;
                    result.temporary = result.temporary.max(child.temporary);
                }
                result.compact = value_envelope("list", compact).map_err(RowBuildError::Source)?;
            }
            ValueSource::Object(fields) => {
                let mut compact =
                    add(2, fields.len().saturating_sub(1) as u64).map_err(RowBuildError::Source)?;
                let mut max = 0;
                for index in 0..fields.len() {
                    self.pay(size_of::<(&str, ValueSource<'_>)>() as u64, 0)?;
                    let (key, value) = fields[index];
                    max = max.max(key.len());
                    let key = self.text(key)?;
                    let child = self.value(value)?;
                    result.native = add(
                        result.native,
                        add(key.native, child.native).map_err(RowBuildError::Source)?,
                    )
                    .map_err(RowBuildError::Source)?;
                    compact = add(
                        compact,
                        add(
                            add(key.compact, 1).map_err(RowBuildError::Source)?,
                            child.compact,
                        )
                        .map_err(RowBuildError::Source)?,
                    )
                    .map_err(RowBuildError::Source)?;
                    result.work = add(
                        result.work,
                        add(key.work, child.work).map_err(RowBuildError::Source)?,
                    )
                    .map_err(RowBuildError::Source)?;
                    result.temporary = result.temporary.max(child.temporary);
                }
                let map = self
                    .layout
                    .map(
                        fields.len(),
                        size_of::<SemanticName>(),
                        size_of::<SemanticValue>(),
                        max,
                    )
                    .map_err(RowBuildError::Source)?;
                result.native =
                    add(result.native, map.native_bytes).map_err(RowBuildError::Source)?;
                result.work = add(result.work, map.work_units).map_err(RowBuildError::Source)?;
                result.temporary =
                    add(result.temporary, map.temporary_bytes).map_err(RowBuildError::Source)?;
                result.compact =
                    value_envelope("object", compact).map_err(RowBuildError::Source)?;
            }
            ValueSource::NodeValue(property) => {
                return with_node_value(property, |value| self.value(value));
            }
            ValueSource::OpaqueJson(property) => {
                // Twice-escaped output is counted while serde emits its first
                // JSON layer. Nothing is collected into String or Value here.
                if self.schema_walk {
                    self.pay(size_of::<NodePropertyRef<'_>>() as u64, 0)?;
                    self.effects.opaque().map_err(RowBuildError::Source)?;
                    self.planned_stage =
                        add(self.planned_stage, 72).map_err(RowBuildError::Source)?;
                    result.native = add(result.native, 128).map_err(RowBuildError::Source)?;
                    result.compact = value_envelope("text", 2).map_err(RowBuildError::Source)?;
                    result.temporary = 72;
                    return Ok(result);
                }
                let work = mul(self.record_upper, 16).map_err(RowBuildError::Source)?;
                if self.shape_only {
                    self.pay(size_of::<NodeProperty>() as u64, 0)?;
                    self.planned_work =
                        add(self.planned_work, work).map_err(RowBuildError::Source)?;
                    self.planned_stage =
                        add(self.planned_stage, 72).map_err(RowBuildError::Source)?;
                    result.native = add(
                        result.native,
                        string_native(self.record_upper)
                            .map_err(RowBuildError::Source)?
                            .max(128),
                    )
                    .map_err(RowBuildError::Source)?;
                    result.compact = value_envelope(
                        "text",
                        add(mul(self.record_upper, 2).map_err(RowBuildError::Source)?, 2)
                            .map_err(RowBuildError::Source)?,
                    )
                    .map_err(RowBuildError::Source)?;
                    result.work = work;
                    result.temporary = 72;
                    return Ok(result);
                }
                self.pay(work, 72)?;
                struct Escaped {
                    raw: u64,
                    escaped: u64,
                    limit: u64,
                }
                impl Write for Escaped {
                    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                        self.raw = self
                            .raw
                            .checked_add(bytes.len() as u64)
                            .filter(|n| *n <= self.limit)
                            .ok_or_else(|| {
                                std::io::Error::other("opaque property exceeds prepaid record")
                            })?;
                        for byte in bytes {
                            let width = match byte {
                                b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 8 | 12 => 2,
                                0..=31 => 6,
                                _ => 1,
                            };
                            self.escaped = self.escaped.checked_add(width).ok_or_else(|| {
                                std::io::Error::other("opaque property escape overflow")
                            })?;
                        }
                        Ok(bytes.len())
                    }
                    fn flush(&mut self) -> std::io::Result<()> {
                        Ok(())
                    }
                }
                let mut count = Escaped {
                    raw: 0,
                    escaped: 0,
                    limit: self.record_upper,
                };
                serde_json::to_writer(&mut count, &property).map_err(|_| {
                    RowBuildError::Source("opaque node property exceeds actual source bound")
                })?;
                result.native = add(
                    result.native,
                    string_native(count.raw)
                        .map_err(RowBuildError::Source)?
                        .max(128),
                )
                .map_err(RowBuildError::Source)?;
                result.compact = value_envelope(
                    "text",
                    add(count.escaped, 2).map_err(RowBuildError::Source)?,
                )
                .map_err(RowBuildError::Source)?;
                result.work = mul(count.raw, 16).map_err(RowBuildError::Source)?;
                result.temporary = 72;
            }
        }
        Ok(result)
    }
}
pub(super) fn emit_value(value: ValueSource<'_>) -> Result<SemanticValue, &'static str> {
    Ok(match value {
        ValueSource::Null => SemanticValue::Null,
        ValueSource::Bool(v) => SemanticValue::Bool(v),
        ValueSource::Integer(v) => SemanticValue::Integer(v),
        ValueSource::Number(v) => SemanticValue::Number(v),
        ValueSource::Text(v) | ValueSource::TitleText(v) | ValueSource::PropertyText(v) => {
            SemanticValue::Text(v.to_owned())
        }
        ValueSource::Reference(v) => SemanticValue::Reference(Box::new(v.emit()?)),
        ValueSource::List(values) => SemanticValue::List(
            values
                .iter()
                .copied()
                .map(emit_value)
                .collect::<Result<_, _>>()?,
        ),
        ValueSource::Object(fields) => SemanticValue::Object(
            fields
                .iter()
                .map(|(key, value)| Ok((name(key)?, emit_value(*value)?)))
                .collect::<Result<_, &'static str>>()?,
        ),
        ValueSource::NodeValue(property) => return with_node_value(property, emit_value),
        ValueSource::OpaqueJson(property) => SemanticValue::Text(
            serde_json::to_string(&property).map_err(|_| "node property serialization failed")?,
        ),
    })
}
pub(super) fn geometry_key(key: &str) -> bool {
    matches!(
        key,
        "blueprint.position_x" | "blueprint.position_y" | "blueprint.width" | "blueprint.height"
    )
}

#[derive(Default)]
pub(super) struct PropertyMetrics {
    pub(super) count: usize,
    pub(super) body_count: usize,
    pub(super) max_key: usize,
    pub(super) body_max_key: usize,
    pub(super) entries_compact: u64,
    pub(super) body_entries_compact: u64,
    pub(super) values_native: u64,
    pub(super) body_values_native: u64,
    pub(super) work: u64,
    pub(super) temporary: u64,
    pub(super) title_value: u64,
    pub(super) enabled_value: u64,
}
pub(super) struct PropertyMeter<'m, 'a, L, F> {
    pub(super) meter: &'m mut Meter<'a, L, F>,
    pub(super) metrics: PropertyMetrics,
}
impl<L: SchemaContainerLayout, E, F: FnMut(SchemaPreparationCost) -> Result<(), E>> PropertyVisitor
    for PropertyMeter<'_, '_, L, F>
{
    type Error = RowBuildError<E>;
    fn eligibility_slot(&mut self) -> Result<(), Self::Error> {
        if self.meter.schema_walk {
            self.meter.effects.eligibility_lookups =
                add(self.meter.effects.eligibility_lookups, 4).map_err(RowBuildError::Source)?;
        }
        Ok(())
    }
    fn property(
        &mut self,
        key: &'static str,
        value: ValueSource<'_>,
        mutable: bool,
    ) -> Result<(), Self::Error> {
        self.meter.pay(size_of::<SemanticProperty>() as u64, 0)?;
        let key_metric = self.meter.text(key)?;
        let value = self.meter.value(value)?;
        let compact = add(
            add(key_metric.compact, 1).map_err(RowBuildError::Source)?,
            property_envelope(
                value.compact,
                if self.meter.schema_walk {
                    false
                } else {
                    mutable
                },
            )
            .map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
        let native = add(key_metric.native, value.native).map_err(RowBuildError::Source)?;
        self.metrics.count += 1;
        self.metrics.max_key = self.metrics.max_key.max(key.len());
        self.metrics.entries_compact =
            add(self.metrics.entries_compact, compact).map_err(RowBuildError::Source)?;
        self.metrics.values_native =
            add(self.metrics.values_native, native).map_err(RowBuildError::Source)?;
        self.metrics.work = add(
            self.metrics.work,
            add(key_metric.work, value.work).map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
        self.metrics.temporary = self.metrics.temporary.max(value.temporary);
        if !geometry_key(key) {
            self.metrics.body_count += 1;
            self.metrics.body_max_key = self.metrics.body_max_key.max(key.len());
            self.metrics.body_entries_compact =
                add(self.metrics.body_entries_compact, compact).map_err(RowBuildError::Source)?;
            self.metrics.body_values_native =
                add(self.metrics.body_values_native, native).map_err(RowBuildError::Source)?;
        }
        if key == "blueprint.title" {
            self.metrics.title_value = value.compact;
        }
        if key == "blueprint.enabled" {
            self.metrics.enabled_value = value.compact;
        }
        Ok(())
    }
}
pub(super) fn json_object_bytes(entries: u64, count: usize) -> Result<u64, &'static str> {
    add(add(2, count.saturating_sub(1) as u64)?, entries)
}
pub(super) fn map_schema_error<E>(error: SchemaBuildError<E>) -> RowBuildError<E> {
    match error {
        SchemaBuildError::Reservation(error) => RowBuildError::Reservation(error),
        SchemaBuildError::Source(error) => RowBuildError::Source(error),
    }
}
pub(super) fn pay_eligibility<
    L: SchemaContainerLayout,
    E,
    F: FnMut(SchemaPreparationCost) -> Result<(), E>,
>(
    source: &NodeRowSource<'_>,
    meter: &mut Meter<'_, L, F>,
) -> Result<u64, RowBuildError<E>> {
    let Some(definition) = source.definition else {
        return Ok(0);
    };
    let NodePropertyRef::LibraryCall(call) = source.node.property else {
        return Ok(0);
    };
    if call.import.is_none() || call.function_id.is_empty() {
        return Ok(0);
    }
    if let Some(lookup) = source.signature_lookup {
        let work = mul(lookup.source_work, 4).map_err(RowBuildError::Source)?;
        let temporary = mul(lookup.source_temporary, 4).map_err(RowBuildError::Source)?;
        meter.pay(work, temporary)?;
        let Some(NodeProperty::LibraryCall(author)) = source.node.author_property else {
            return Err(RowBuildError::Source(
                "selected cached row requires its complete author property source",
            ));
        };
        lookup.lookup.library_callable(author).map_err(|_| {
            RowBuildError::Source(
                "selected node eligibility source is missing from the matched signature cache",
            )
        })?;
        return Ok(work);
    }
    let mut work = 0;
    for import in &definition.library_imports {
        meter.pay(
            (4 * size_of::<blueprint_definition::LibraryImport>()) as u64,
            0,
        )?;
        work = add(
            work,
            (4 * size_of::<blueprint_definition::LibraryImport>()) as u64,
        )
        .map_err(RowBuildError::Source)?;
        if Some(import.id) != call.import {
            continue;
        }
        for function in &import.library.functions {
            meter.pay(
                (4 * size_of::<blueprint_definition::function_library::CallableSpec>()) as u64,
                0,
            )?;
            work = add(
                work,
                (4 * size_of::<blueprint_definition::function_library::CallableSpec>()) as u64,
            )
            .map_err(RowBuildError::Source)?;
            let compare = add(function.id.len() as u64, call.function_id.len() as u64)
                .map_err(RowBuildError::Source)?;
            meter.pay(mul(compare, 4).map_err(RowBuildError::Source)?, 0)?;
            work = add(work, mul(compare, 4).map_err(RowBuildError::Source)?)
                .map_err(RowBuildError::Source)?;
        }
        for reference in &import.callables {
            meter.pay(
                (4 * size_of::<blueprint_definition::function_library::ExactCallableRef>()) as u64,
                0,
            )?;
            work = add(
                work,
                (4 * size_of::<blueprint_definition::function_library::ExactCallableRef>()) as u64,
            )
            .map_err(RowBuildError::Source)?;
            let compare = add(
                reference.identity.function_id.len() as u64,
                call.function_id.len() as u64,
            )
            .map_err(RowBuildError::Source)?;
            meter.pay(mul(compare, 4).map_err(RowBuildError::Source)?, 0)?;
            work = add(work, mul(compare, 4).map_err(RowBuildError::Source)?)
                .map_err(RowBuildError::Source)?;
        }
    }
    Ok(work)
}
/// Measures the exact row definition, including real author-source enrichment.
/// No owning node/reference/schema or property JSON exists during this step.
#[cfg(test)]
pub(crate) fn measure_node_row<'s, 'a, E>(
    source: &'s NodeRowSource<'a>,
    layout: &impl SchemaContainerLayout,
    reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<MeasuredNodeRow<'s, 'a>, RowBuildError<E>> {
    measure_node_row_inner(source, layout, reserve, None, false, None, false, None)
}
pub(super) fn measure_node_row_inner<'s, 'a, E>(
    source: &'s NodeRowSource<'a>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
    prepared: Option<&'s PreparedRowSchema<'a>>,
    shape_only: bool,
    planned: Option<&mut (u64, u64)>,
    schema_walk: bool,
    effects: Option<&mut SchemaEffects>,
) -> Result<MeasuredNodeRow<'s, 'a>, RowBuildError<E>> {
    let mut meter = Meter {
        layout,
        reserve: &mut reserve,
        record_upper: source.record_compact_upper,
        shape_only,
        schema_walk,
        effects: SchemaEffects::default(),
        planned_work: 0,
        planned_stage: 0,
    };
    meter.pay(size_of::<NodeRowSource<'_>>() as u64, 0)?;
    if source.registry.template != source.node.template {
        return Err(RowBuildError::Source(
            "row definition does not match author template",
        ));
    }
    let eligibility_work = if schema_walk {
        0
    } else {
        pay_eligibility(source, &mut meter)?
    };
    let eligibility_temporary = if eligibility_work == 0 {
        0
    } else {
        source
            .signature_lookup
            .map_or(Ok(0), |lookup| mul(lookup.source_temporary, 4))
            .map_err(RowBuildError::Source)?
    };
    let mut props = PropertyMeter {
        meter: &mut meter,
        metrics: PropertyMetrics::default(),
    };
    source.visit_properties_mode(&mut props, schema_walk)?;
    let props = props.metrics;
    let map = layout
        .map(
            props.count,
            size_of::<SemanticName>(),
            size_of::<SemanticProperty>(),
            props.max_key,
        )
        .map_err(RowBuildError::Source)?;
    let body_map = layout
        .map(
            props.body_count,
            size_of::<SemanticName>(),
            size_of::<SemanticProperty>(),
            props.body_max_key,
        )
        .map_err(RowBuildError::Source)?;
    let props_compact =
        json_object_bytes(props.entries_compact, props.count).map_err(RowBuildError::Source)?;
    let body_props_compact = json_object_bytes(props.body_entries_compact, props.body_count)
        .map_err(RowBuildError::Source)?;
    let props_native = add(props.values_native, map.native_bytes).map_err(RowBuildError::Source)?;
    let body_props_native =
        add(props.body_values_native, body_map.native_bytes).map_err(RowBuildError::Source)?;
    let reference = source.reference(RefTarget::Node(source.graph, source.node.id));
    let reference = if schema_walk {
        reference.schema()
    } else {
        reference
    };
    let graph = source.reference(RefTarget::Graph(source.graph));
    let graph = if schema_walk { graph.schema() } else { graph };
    let node_ref = meter.reference(reference)?;
    let relation_source = meter.reference(reference)?;
    let graph_ref = meter.reference(graph)?;
    let kind = meter.text(source.registry.kind.as_str())?;
    let label = meter.record_text(source.title(), RowVariable::TitleUtf8, false)?;
    let description = meter.text(&source.registry.description)?;
    let relation_kind = meter.text("semantic.contained_by")?;
    let origin_kind = meter.text("editor.blueprint_node")?;
    meter.pay((size_of::<RefSource>() * 16) as u64, 0)?;
    let origin_path = path_len(reference.target).map_err(RowBuildError::Source)?;
    let mut action_native = 128;
    let mut action_compact = 2;
    let mut action_count = 0u64;
    let mut max_operation_bytes = 0u64;
    let mut action_work = 0;
    let mut action_temporary = 0;
    for operation in source.action_names_mode(schema_walk) {
        // Search the actual schema, paying before reading/comparing candidates.
        if prepared.is_none() {
            for segment in source.actions.segments {
                meter.pay(size_of::<&[actions::OperationSource<'_>]>() as u64, 0)?;
                for candidate in *segment {
                    meter.pay(size_of::<actions::OperationSource<'_>>() as u64, 0)?;
                    meter.pay(
                        mul(
                            add(
                                candidate.action.operation.len() as u64,
                                operation.len() as u64,
                            )
                            .map_err(RowBuildError::Source)?,
                            4,
                        )
                        .map_err(RowBuildError::Source)?,
                        0,
                    )?;
                }
            }
        }
        let action = prepared
            .and_then(|schema| schema.action(operation).map(|item| item.action))
            .or_else(|| {
                if prepared.is_none() {
                    source.actions.action(operation)
                } else {
                    None
                }
            });
        let Some(action) = action else {
            // normalize_graph_node has always filter_mapped raw affordances
            // through the actual Behavior catalog. Author projection preserves
            // that rule after the catalog lookup has been prepaid. Raw getters
            // require every declared raw action and never synthesize a fallback.
            if source.definition.is_some() || schema_walk {
                continue;
            }
            return Err(RowBuildError::MissingAffordance { operation });
        };
        let metrics = if let Some(schema) = prepared {
            meter.pay(size_of::<PreparedRowAction<'_>>() as u64, 0)?;
            schema
                .action(operation)
                .expect("selected prepared action")
                .metrics
        } else {
            actions::measure_action(&action, layout, &mut *meter.reserve)
                .map_err(map_schema_error)?
        };
        max_operation_bytes = max_operation_bytes.max(action.operation.len() as u64);
        action_native = add(
            action_native,
            add(
                metrics.native_bytes,
                (3 * size_of::<SemanticActionDescriptor>()) as u64,
            )
            .map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
        action_compact = add(action_compact, metrics.json_bytes).map_err(RowBuildError::Source)?;
        action_work = add(action_work, metrics.work_units).map_err(RowBuildError::Source)?;
        action_temporary =
            add(action_temporary, metrics.temporary_bytes).map_err(RowBuildError::Source)?;
        action_count += 1;
    }
    action_compact =
        add(action_compact, action_count.saturating_sub(1)).map_err(RowBuildError::Source)?;
    // Match SemanticSnapshot::canonicalize using actual count/name widths.
    // The owning emitter's unstable sort needs no temporary allocation.
    action_work = add(
        action_work,
        mul(
            mul(action_count, action_count).map_err(RowBuildError::Source)?,
            mul(max_operation_bytes, 2).map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?,
    )
    .map_err(RowBuildError::Source)?;
    let state = SemanticState {
        enabled: if schema_walk { false } else { source.enabled() },
        selected: !schema_walk && source.definition.is_none() && source.selected,
        ..Default::default()
    };
    let relation = RelationSource {
        kind: "semantic.contained_by",
        source: reference,
        target: graph,
        label: None,
    };
    let origin = OriginSource {
        source_kind: "editor.blueprint_node",
        document: Some(source.document),
        path: Some(DisplaySource(RefPath(reference.target))),
        span: None,
    };
    // All inputs to these serializer calls have already been visited/reserved.
    let fields = [
        ("reference", node_ref.compact),
        ("kind", kind.compact),
        ("label", label.compact),
        ("description", description.compact),
        ("state", json_count(&state).map_err(RowBuildError::Source)?),
        ("properties", props_compact),
        (
            "relations",
            add(json_count(&relation).map_err(RowBuildError::Source)?, 2)
                .map_err(RowBuildError::Source)?,
        ),
        ("affordances", action_compact),
        (
            "origin",
            json_count(&origin).map_err(RowBuildError::Source)?,
        ),
    ];
    let mut compact = 2 + (fields.len() - 1) as u64;
    for (key, bytes) in fields {
        compact = add(
            compact,
            add(
                add(json_count(key).map_err(RowBuildError::Source)?, 1)
                    .map_err(RowBuildError::Source)?,
                bytes,
            )
            .map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
    }
    let mut native = size_of::<SemanticNode>() as u64;
    for bytes in [
        node_ref.native,
        relation_source.native,
        graph_ref.native,
        kind.native,
        label.native,
        description.native,
        relation_kind.native,
        origin_kind.native,
        string_native(origin_path).map_err(RowBuildError::Source)?,
        props_native,
        action_native,
        (4 * size_of::<SemanticRelation>() + 128) as u64,
    ] {
        native = add(native, bytes).map_err(RowBuildError::Source)?;
    }
    let metrics = NodeRowMetrics {
        native_bytes: native,
        compact_bytes: compact,
        body_native_bytes: add(
            native
                .checked_sub(props_native)
                .ok_or(RowBuildError::Source("row body native underflow"))?,
            body_props_native,
        )
        .map_err(RowBuildError::Source)?,
        body_compact_bytes: add(
            compact
                .checked_sub(props_compact)
                .ok_or(RowBuildError::Source("row body compact underflow"))?,
            body_props_compact,
        )
        .map_err(RowBuildError::Source)?,
        label_compact_bytes: label.compact,
        title_value_compact_bytes: props.title_value,
        enabled_value_compact_bytes: props.enabled_value,
        state_enabled_compact_bytes: json_count(&source.enabled())
            .map_err(RowBuildError::Source)?,
        work_units: add(
            add(
                add(
                    mul(native, 8).map_err(RowBuildError::Source)?,
                    mul(compact, 4).map_err(RowBuildError::Source)?,
                )
                .map_err(RowBuildError::Source)?,
                props.work,
            )
            .map_err(RowBuildError::Source)?,
            add(action_work, eligibility_work).map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?,
        temporary_bytes: add(
            add(
                add(props.temporary, map.temporary_bytes).map_err(RowBuildError::Source)?,
                add(action_temporary, 72).map_err(RowBuildError::Source)?,
            )
            .map_err(RowBuildError::Source)?,
            eligibility_temporary,
        )
        .map_err(RowBuildError::Source)?,
        eligibility_work_units: eligibility_work,
        eligibility_temporary_bytes: eligibility_temporary,
    };
    if let Some(planned) = planned {
        *planned = (meter.planned_work, meter.planned_stage);
    }
    if let Some(effects) = effects {
        *effects = meter.effects;
    }
    Ok(MeasuredNodeRow {
        source,
        metrics,
        prepared,
    })
}
/// Uses the same borrowed property/Ref/action sources that were measured. The
/// callback locks owning work and bytes before the first name, path, or Vec.
pub(crate) fn materialize_node_row<E>(
    measured: MeasuredNodeRow<'_, '_>,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<SemanticNode, RowBuildError<E>> {
    let metrics = measured.metrics;
    reserve(SchemaPreparationCost {
        work_units: metrics.work_units,
        staged_bytes: add(metrics.native_bytes, metrics.temporary_bytes)
            .map_err(RowBuildError::Source)?,
        resident_bytes: metrics.native_bytes,
    })
    .map_err(RowBuildError::Reservation)?;
    emit_node_row_prepared(measured.source, measured.prepared).map_err(|error| match error {
        RowEmitError::Source(message) => RowBuildError::Source(message),
        RowEmitError::MissingAffordance(operation) => {
            RowBuildError::MissingAffordance { operation }
        }
    })
}
/// Pure getter compatibility. Formal Project preparation calls measure and
/// materialize with its original budget; this function creates no budget waiver.
pub(crate) fn utility_node_row(source: &NodeRowSource<'_>) -> SemanticNode {
    emit_node_row(source).expect("valid borrowed node row source")
}
#[derive(Debug)]
pub(super) enum RowEmitError {
    Source(&'static str),
    MissingAffordance(&'static str),
}
impl From<&'static str> for RowEmitError {
    fn from(message: &'static str) -> Self {
        Self::Source(message)
    }
}
pub(super) fn emit_node_row(source: &NodeRowSource<'_>) -> Result<SemanticNode, RowEmitError> {
    emit_node_row_prepared(source, None)
}
pub(super) fn emit_node_row_prepared(
    source: &NodeRowSource<'_>,
    prepared: Option<&PreparedRowSchema<'_>>,
) -> Result<SemanticNode, RowEmitError> {
    struct Emit(BTreeMap<SemanticName, SemanticProperty>);
    impl PropertyVisitor for Emit {
        type Error = &'static str;
        fn property(
            &mut self,
            key: &'static str,
            value: ValueSource<'_>,
            mutable: bool,
        ) -> Result<(), Self::Error> {
            self.0.insert(
                name(key)?,
                SemanticProperty {
                    value: emit_value(value)?,
                    mutable,
                    sensitive: false,
                },
            );
            Ok(())
        }
    }
    let mut properties = Emit(BTreeMap::new());
    source.visit_properties(&mut properties)?;
    let reference = source.reference(RefTarget::Node(source.graph, source.node.id));
    let mut affordances = Vec::new();
    for operation in source.action_names() {
        let action = prepared
            .and_then(|schema| schema.action(operation).map(|item| item.action))
            .or_else(|| {
                if prepared.is_none() {
                    source.actions.action(operation)
                } else {
                    None
                }
            });
        let Some(action) = action else {
            if source.definition.is_some() {
                continue;
            }
            return Err(RowEmitError::MissingAffordance(operation));
        };
        affordances.push(action.emit()?);
    }
    // Roles select unique operations. This has the same observable order as
    // the snapshot's stable canonical sort, without a sorting allocation.
    affordances.sort_unstable_by(|left, right| left.operation.cmp(&right.operation));
    Ok(SemanticNode {
        reference: reference.emit()?,
        kind: source.registry.kind.clone(),
        label: source.title().to_owned(),
        description: Some(source.registry.description.clone()),
        state: SemanticState {
            enabled: source.enabled(),
            selected: source.definition.is_none() && source.selected,
            ..Default::default()
        },
        properties: properties.0,
        relations: vec![SemanticRelation {
            kind: name("semantic.contained_by")?,
            source: reference.emit()?,
            target: source.reference(RefTarget::Graph(source.graph)).emit()?,
            label: None,
        }],
        affordances,
        origin: Some(SemanticOrigin {
            source_kind: name("editor.blueprint_node")?,
            document: Some(source.document),
            path: Some(RefPath(reference.target).to_string()),
            span: None,
        }),
    })
}
