//! 公共 Title/Enabled 的同协议费用证明。输入只包含真实记录、RowSource、typed Ref
//! 数字和当前 geometry；不认识节点模板、函数或来源名，也不生成候选正文。
use super::super::common_mutation_plan::CommonField;
use super::*;
use cell_project::ProjectDomainTypedActionUpperBound as Upper;
use cell_semantics::{SemanticChange, SemanticDiff, SemanticIdentity, SemanticRef};

#[derive(Clone, Copy, Debug)]
pub(super) struct RecordProjection {
    pub record_native: u64,
    pub record_compact: u64,
    pub body_native: u64,
    pub body_compact: u64,
    pub geometry_native: u64,
    pub label_compact: u64,
    pub title_value_compact: u64,
    pub enabled_value_compact: u64,
    pub state_enabled_compact: u64,
    pub row_work: u64,
    pub row_temporary: u64,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct ReferenceProjection {
    pub native: u64,
    pub compact: u64,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct CommonFieldProof {
    pub delta_bytes: u64,
    pub paired_diff_bytes: u64,
    pub noop_bytes: u64,
    pub old_row_native: u64,
    pub new_row_native: u64,
    #[cfg(test)]
    pub old_row_wire: u64,
    #[cfg(test)]
    pub new_row_wire: u64,
    pub record_native_after: u64,
    pub record_compact_after: u64,
    field: CommonField,
    record_native_before: u64,
    record_compact_before: u64,
    typed_delta_native: u64,
    delta_json_native: u64,
    noop_json_native: u64,
    diff_native: u64,
    diff_without_rows: u64,
    witness_stage: u64,
    ref_stage: u64,
    sort_work: u64,
    row_work_before: u64,
    row_work_after: u64,
    row_temporary: u64,
    row_codec_scratch: u64,
    request_wire: u64,
    known_noop: bool,
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("common field cost addition overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("common field cost multiplication overflow"))
}
fn total(values: &[u64]) -> Result<u64, ProjectCommandError> {
    values.iter().try_fold(0, |a, b| add(a, *b))
}
fn replace(total: u64, before: u64, after: u64) -> Result<u64, ProjectCommandError> {
    total
        .checked_sub(before)
        .and_then(|n| n.checked_add(after))
        .ok_or_else(|| invalid("common field cost substitution overflow"))
}
fn text_native(n: u64) -> Result<u64, ProjectCommandError> {
    add(mul(n, 2)?, 32)
}
fn buffer(bytes: u64) -> Result<u64, ProjectCommandError> {
    add(mul(bytes, 4)?, 256)
}
const TEXT_VALUE: u64 = r#"{"kind":"text","value":}"#.len() as u64;
const BOOL_VALUE: u64 = r#"{"kind":"bool","value":}"#.len() as u64;
const NUMBER_VALUE: u64 = r#"{"kind":"number","value":}"#.len() as u64;
const PROPERTY_CHANGE: u64 =
    r#"{"change":"property_changed","target":,"property":,"before":,"after":}"#.len() as u64;
const NODE_UPDATE: u64 = r#"{"change":"node_updated","before":,"after":}"#.len() as u64;
const NODE_ENABLED: u64 =
    r#"{"change":"node_enabled_changed","target":,"before":,"after":}"#.len() as u64;
const EMPTY_DIFF: u64 =
    r#"{"schema_id":"cell.semantic_diff","schema_version":1,"changes":[]}"#.len() as u64;
const TITLE_EDIT: u64 =
    r#"{"schema_version":1,"asset":,"target":,"edit":{"field":"Title","before":,"after":}}"#.len()
        as u64;
const ENABLED_EDIT: u64 =
    r#"{"schema_version":1,"asset":,"target":,"edit":{"field":"Enabled","before":,"after":}}"#.len()
        as u64;
const NOOP: u64 = r#"{"property_noop":{"revision":,"request":,"delta":}}"#.len() as u64;
const ASSET: u64 = ("asset:".len() + 36 + 2) as u64;

// 与现 serde_json Value/Native 容器布局一致；maps 是节点数而不是业务对象数。
fn json_native(wire: u64, maps: u64, strings: u64) -> Result<u64, ProjectCommandError> {
    let node = (11 * (size_of::<String>() + size_of::<serde_json::Value>())
        + 12 * size_of::<usize>()
        + 256) as u64;
    total(&[
        size_of::<serde_json::Value>() as u64 + 32,
        mul(maps, node)?,
        mul(wire, 2)?,
        mul(strings, 32)?,
    ])
}
fn ref_native(reference: ReferenceProjection) -> Result<u64, ProjectCommandError> {
    mul(reference.native, 2)
}
fn text_value_native(payload: u64) -> Result<u64, ProjectCommandError> {
    total(&[
        size_of::<SemanticValue>() as u64 + 32,
        text_native(4)?,
        text_native(payload)?,
    ])
}
fn change_base(tag: &str) -> Result<u64, ProjectCommandError> {
    add(
        size_of::<SemanticChange>() as u64,
        text_native(tag.len() as u64)?,
    )
}
fn property_native(
    reference: ReferenceProjection,
    property: &str,
    before: u64,
    after: u64,
) -> Result<u64, ProjectCommandError> {
    total(&[
        change_base("property_changed")?,
        ref_native(reference)?,
        text_native(property.len() as u64)?,
        before,
        after,
    ])
}
fn enabled_native(reference: ReferenceProjection) -> Result<u64, ProjectCommandError> {
    add(change_base("node_enabled_changed")?, ref_native(reference)?)
}
fn diff_vec_native(changes: u64) -> Result<u64, ProjectCommandError> {
    total(&[
        size_of::<SemanticDiff>() as u64 + 32,
        text_native("cell.semantic_diff".len() as u64)?,
        512,
        mul(changes, (4 * size_of::<SemanticChange>() + 128) as u64)?,
    ])
}
fn witness_wire(
    reference: u64,
    property: &str,
    before: u64,
    after: u64,
) -> Result<u64, ProjectCommandError> {
    total(&[
        PROPERTY_CHANGE,
        reference,
        property.len() as u64 + 2,
        before,
        after,
    ])
}
fn finish_common(
    mut proof: CommonFieldProof,
    target: ReferenceProjection,
    old_raw: u64,
    new_raw: u64,
    revision: u64,
) -> Result<CommonFieldProof, ProjectCommandError> {
    proof.noop_bytes = total(&[
        NOOP,
        compact_count(&revision)?,
        proof.request_wire,
        proof.delta_bytes,
    ])?;
    // NodeDelta 有4个非空map；no-op还有外壳2节点、request 6个map（六字段root保守2节点）。
    let (delta_strings, noop_strings, tag) = match proof.field {
        CommonField::Title => (20, 51, "Title"),
        CommonField::Enabled => (18, 48, "Enabled"),
    };
    proof.delta_json_native = json_native(proof.delta_bytes, 4, delta_strings)?;
    proof.noop_json_native = json_native(proof.noop_bytes, 13, noop_strings)?;
    proof.typed_delta_native = total(&[
        size_of::<NodeDelta>() as u64 + 64,
        text_native(ASSET - 2)?,
        ref_native(target)?,
        text_native(tag.len() as u64)?,
        old_raw,
        new_raw,
    ])?;
    Ok(proof)
}
/// 四个实际presentation值的同codec字节；没有Ref factory、String或JSON Value分配。
pub(super) fn geometry_wire(geometry: [f32; 4]) -> Result<u64, ProjectCommandError> {
    if geometry
        .iter()
        .any(|v| !v.is_finite() || v.abs() > 10_000_000.)
        || geometry[2] <= 0.
        || geometry[3] <= 0.
    {
        return Err(invalid(
            "common field geometry is outside the current presentation contract",
        ));
    }
    let mut bytes = 0;
    for (name, value, mutable) in [
        ("blueprint.position_x", geometry[0], true),
        ("blueprint.position_y", geometry[1], true),
        ("blueprint.width", geometry[2], false),
        ("blueprint.height", geometry[3], false),
    ] {
        let number = add(NUMBER_VALUE, compact_count(&f64::from(value))?)?;
        let property = total(&[
            r#"{"value":,"mutable":,"sensitive":false}"#.len() as u64,
            number,
            if mutable { 4 } else { 5 },
        ])?;
        bytes = add(bytes, total(&[name.len() as u64 + 4, property])?)?;
    }
    Ok(bytes)
}
pub(super) fn title(
    m: RecordProjection,
    target: ReferenceProjection,
    old_title_len: usize,
    new_title: &str,
    geometry: [f32; 4],
    request_wire: u64,
    revision: u64,
) -> Result<CommonFieldProof, ProjectCommandError> {
    let old_len = old_title_len as u64;
    let new_len = new_title.len() as u64;
    if m.label_compact < add(old_len, 2)?
        || m.title_value_compact != add(TEXT_VALUE, m.label_compact)?
    {
        return Err(invalid(
            "common title metrics differ from the actual title schema",
        ));
    }
    let new_string = compact_count(new_title)?;
    let new_value = add(TEXT_VALUE, new_string)?;
    let new_body = replace(
        replace(m.body_compact, m.label_compact, new_string)?,
        m.title_value_compact,
        new_value,
    )?;
    let new_body_native = replace(
        m.body_native,
        mul(2, text_native(old_len)?)?,
        mul(2, text_native(new_len)?)?,
    )?;
    let geometry = geometry_wire(geometry)?;
    let old_wire = add(m.body_compact, geometry)?;
    let new_wire = add(new_body, geometry)?;
    let old_native = add(m.body_native, m.geometry_native)?;
    let new_native = add(new_body_native, m.geometry_native)?;
    // JSON string再作为Text：Q中的每个字节最多二次转义。也用原UTF长度给出第二独立界。
    let quoted = |q: u64, raw: u64| -> Result<u64, ProjectCommandError> {
        let a = add(mul(2, q)?, 2)?;
        let b = mul(3, q)?
            .checked_sub(mul(2, raw)?)
            .ok_or_else(|| invalid("title witness source width underflow"))?;
        add(TEXT_VALUE, a.min(b))
    };
    let witness = witness_wire(
        target.compact,
        "behavior.node_title",
        quoted(m.label_compact, old_len)?,
        quoted(new_string, new_len)?,
    )?;
    let one = total(&[EMPTY_DIFF, NODE_UPDATE, old_wire, new_wire, witness, 1])?;
    let witness_native = property_native(
        target,
        "behavior.node_title",
        text_value_native(m.label_compact)?,
        text_value_native(new_string)?,
    )?;
    let diff_without_rows = mul(
        2,
        total(&[
            diff_vec_native(2)?,
            witness_native,
            change_base("node_updated")?,
        ])?,
    )?;
    // 只从实际RowSource的完整行量推容器Clone/闭合retained投影；不从NodeData猜row。
    let row_receipt = mul(8, mul(2, add(old_native, new_native)?)?)?;
    let row_work_after = replace(
        replace(
            replace(m.row_work, mul(8, m.body_native)?, mul(8, new_body_native)?)?,
            mul(4, m.body_compact)?,
            mul(4, new_body)?,
        )?,
        old_len,
        new_len,
    )?;
    let proof = CommonFieldProof {
        delta_bytes: total(&[
            TITLE_EDIT,
            ASSET,
            target.compact,
            m.label_compact,
            new_string,
        ])?,
        paired_diff_bytes: mul(2, one)?,
        noop_bytes: 0,
        old_row_native: old_native,
        new_row_native: new_native,
        #[cfg(test)]
        old_row_wire: old_wire,
        #[cfg(test)]
        new_row_wire: new_wire,
        record_native_after: replace(
            m.record_native,
            text_native(old_len)?,
            text_native(new_len)?,
        )?,
        record_compact_after: replace(m.record_compact, m.label_compact, new_string)?,
        field: CommonField::Title,
        record_native_before: m.record_native,
        record_compact_before: m.record_compact,
        typed_delta_native: 0,
        delta_json_native: 0,
        noop_json_native: 0,
        diff_native: add(diff_without_rows, row_receipt)?,
        diff_without_rows,
        witness_stage: total(&[
            mul(4, add(text_native(old_len)?, text_native(new_len)?)?)?,
            mul(2, add(buffer(m.label_compact)?, buffer(new_string)?)?)?,
        ])?,
        ref_stage: mul(8, ref_native(target)?)?,
        sort_work: 0,
        row_work_before: add(m.row_work, mul(4, geometry)?)?,
        row_work_after: add(row_work_after, mul(4, geometry)?)?,
        row_temporary: m.row_temporary,
        row_codec_scratch: mul(2, add(old_native, new_native)?)?,
        request_wire,
        known_noop: false,
    };
    finish_common(
        proof,
        target,
        text_native(old_len)?,
        text_native(new_len)?,
        revision,
    )
}
pub(super) fn enabled(
    m: RecordProjection,
    node_ref: ReferenceProjection,
    pin_ref: ReferenceProjection,
    pins: usize,
    new_value: bool,
    request_wire: u64,
    revision: u64,
) -> Result<CommonFieldProof, ProjectCommandError> {
    let old = m.state_enabled_compact;
    let new = if new_value { 4 } else { 5 };
    if !matches!(old, 4 | 5) || m.enabled_value_compact != add(BOOL_VALUE, old)? {
        return Err(invalid(
            "common enabled metrics differ from the actual bool schema",
        ));
    }
    let known_noop = old == new;
    let count = pins as u64;
    let witness = witness_wire(
        node_ref.compact,
        "behavior.node_enabled",
        add(TEXT_VALUE, old + 2)?,
        add(TEXT_VALUE, new + 2)?,
    )?;
    let property = witness_wire(
        node_ref.compact,
        "blueprint.enabled",
        add(BOOL_VALUE, old)?,
        add(BOOL_VALUE, new)?,
    )?;
    let node = total(&[NODE_ENABLED, node_ref.compact, old, new])?;
    let pin = total(&[NODE_ENABLED, pin_ref.compact, old, new])?;
    let changes = add(count, 3)?;
    let one = total(&[
        EMPTY_DIFF,
        witness,
        property,
        node,
        mul(count, pin)?,
        changes - 1,
    ])?;
    let bool_native = add(size_of::<SemanticValue>() as u64 + 32, text_native(4)?)?;
    let one_native = total(&[
        diff_vec_native(changes)?,
        property_native(
            node_ref,
            "behavior.node_enabled",
            text_value_native(old)?,
            text_value_native(new)?,
        )?,
        property_native(node_ref, "blueprint.enabled", bool_native, bool_native)?,
        enabled_native(node_ref)?,
        mul(count, enabled_native(pin_ref)?)?,
    ])?;
    let ref_native_total = add(
        mul(8, ref_native(node_ref)?)?,
        mul(3, mul(count, ref_native(pin_ref)?)?)?,
    )?;
    // pins collect + unstable sort + 双Diff。三个Ref副本/Pin，Vec grow容量/路径另计。
    let levels = if pins == 0 {
        0
    } else {
        usize::BITS - pins.leading_zeros()
    } as u64;
    let sort_work = mul(mul(count, levels)?, mul(pin_ref.compact, 2)?)?;
    let proof = CommonFieldProof {
        delta_bytes: total(&[ENABLED_EDIT, ASSET, node_ref.compact, old, new])?,
        paired_diff_bytes: if known_noop {
            2 * EMPTY_DIFF
        } else {
            mul(2, one)?
        },
        noop_bytes: 0,
        old_row_native: 0,
        new_row_native: 0,
        #[cfg(test)]
        old_row_wire: 0,
        #[cfg(test)]
        new_row_wire: 0,
        record_native_after: m.record_native,
        record_compact_after: replace(m.record_compact, old, new)?,
        field: CommonField::Enabled,
        record_native_before: m.record_native,
        record_compact_before: m.record_compact,
        typed_delta_native: 0,
        delta_json_native: 0,
        noop_json_native: 0,
        diff_native: if known_noop {
            mul(2, diff_vec_native(0)?)?
        } else {
            mul(2, one_native)?
        },
        diff_without_rows: mul(2, one_native)?,
        witness_stage: mul(4, add(buffer(old)?, buffer(new)?)?)?,
        ref_stage: add(
            ref_native_total,
            add(
                mul(count, (4 * size_of::<SemanticRef>() + 128) as u64)?,
                512,
            )?,
        )?,
        sort_work,
        row_work_before: 0,
        row_work_after: 0,
        row_temporary: 0,
        row_codec_scratch: mul(
            2,
            add(
                mul(3, ref_native(node_ref)?)?,
                mul(count, ref_native(pin_ref)?)?,
            )?,
        )?,
        request_wire,
        known_noop,
    };
    finish_common(proof, node_ref, 0, 0, revision)
}
impl CommonFieldProof {
    pub(super) fn fits(&self, max_delta: u64, max_pair: u64) -> bool {
        self.delta_bytes <= max_delta
            && self.paired_diff_bytes <= max_pair
            && self.noop_bytes <= max_delta
    }
    /// 第四门是当前完整document增长，不是旧的16KiB单record门。
    pub(super) fn document_after(
        &self,
        current_encoded_upper: u64,
    ) -> Result<u64, ProjectCommandError> {
        replace(
            current_encoded_upper,
            self.record_compact_before,
            self.record_compact_after,
        )
    }
    pub(super) fn fits_document(&self, current_encoded_upper: u64, max_body: u64) -> bool {
        self.document_after(current_encoded_upper)
            .is_ok_and(|bytes| bytes <= max_body)
    }
    /// extra仅由父层提供真实persistent index路径、Working/NodeImage wrapper和此次
    /// RowSource metadata测量的已证明费用；本函数不另开额度池，也不伪造这些成本。
    pub(super) fn upper(
        &self,
        request_native: u64,
        extra: Upper,
    ) -> Result<Upper, ProjectCommandError> {
        let records = add(self.record_native_before, self.record_native_after)?;
        let record_wire = add(self.record_compact_before, self.record_compact_after)?;
        // make_mut副本/字段替换、NodeData校验集合、恢复base时两个完整record比较Vec。
        let record_stage = total(&[
            mul(records, 2)?,
            mul(
                4,
                add(
                    buffer(self.record_compact_before)?,
                    buffer(self.record_compact_after)?,
                )?,
            )?,
        ])?;
        let record_work = total(&[mul(records, 8)?, mul(record_wire, 16)?])?;
        let changed_rows = if self.field == CommonField::Title {
            total(&[
                mul(3, add(self.old_row_native, self.new_row_native)?)?,
                mul(6, self.row_temporary)?,
            ])?
        } else {
            0
        };
        let row_work = mul(3, add(self.row_work_before, self.row_work_after)?)?;
        let changed_resident = total(&[
            self.delta_json_native,
            self.diff_native,
            size_of::<ProjectDomainDeltaResult>() as u64 + 64,
        ])?;
        let changed_stage = total(&[
            record_stage,
            self.typed_delta_native,
            self.delta_json_native,
            self.diff_without_rows,
            changed_rows,
            self.witness_stage,
            self.ref_stage,
            self.row_codec_scratch,
            mul(2, buffer(self.delta_bytes)?)?,
            buffer(self.paired_diff_bytes)?,
            request_native,
        ])?
        .max(changed_resident);
        let noop_resident = total(&[
            self.noop_json_native,
            mul(2, diff_vec_native(0)?)?,
            size_of::<ProjectDomainDeltaResult>() as u64 + 64,
        ])?;
        let noop_stage_once = total(&[
            record_stage,
            self.ref_stage,
            self.typed_delta_native,
            self.noop_json_native,
            mul(2, buffer(self.delta_bytes)?)?,
            buffer(self.noop_bytes)?,
            request_native,
        ])?
        .max(noop_resident);
        // Core is_noop_action 必须重新prepare并比较两份proof；两次apply/record校验
        // 都付费，MAX revision不会因此获得绕过identity/endpoint的免费路径。
        let noop_stage = total(&[mul(2, noop_stage_once)?, mul(2, buffer(self.noop_bytes)?)?])?;
        let mut result = if self.known_noop {
            Upper {
                work_units: total(&[
                    mul(record_work, 2)?,
                    mul(self.noop_bytes, 20)?,
                    mul(request_native, 2)?,
                ])?,
                staged_bytes: noop_stage,
                resident_bytes: noop_resident,
            }
        } else {
            Upper {
                work_units: total(&[
                    mul(record_work, 2)?,
                    row_work,
                    self.sort_work,
                    mul(
                        total(&[
                            self.delta_bytes,
                            self.paired_diff_bytes,
                            self.noop_bytes,
                            self.request_wire,
                        ])?,
                        8,
                    )?,
                    mul(changed_stage.max(noop_stage), 2)?,
                ])?,
                staged_bytes: changed_stage.max(noop_stage),
                resident_bytes: changed_resident.max(noop_resident),
            }
        };
        result.work_units = add(result.work_units, mul(extra.work_units, 2)?)?;
        result.staged_bytes = add(result.staged_bytes, mul(extra.staged_bytes, 2)?)?;
        result.resident_bytes = add(result.resident_bytes, extra.resident_bytes)?;
        Ok(result)
    }
}

/// Common fields 的borrowed request布局；与旧已验policy相同，不让SemanticPath
/// serde(into=String)在typed preflight先克隆。身份/endpoint合法性仍由原validator核。
pub(super) fn request_native(
    request: &SemanticActionRequest,
) -> Result<Option<u64>, ProjectCommandError> {
    let SemanticActionRequest {
        request_id: _,
        target,
        operation,
        arguments,
        expected_revision: _,
        dry_run: _,
    } = request;
    let SemanticRef { kind, identity } = target;
    let SemanticIdentity::DocumentPath { document: _, path } = identity else {
        return Ok(None);
    };
    let creation = operation.as_str() == "blueprint.library_call_create"
        && arguments
            .values()
            .all(|value| matches!(value, SemanticValue::Text(_) | SemanticValue::Number(_)));
    if !creation {
        if operation.as_str() != "blueprint.property_set" || arguments.len() != 2 {
            return Ok(None);
        }
        let property = arguments
            .iter()
            .find(|(key, _)| key.as_str() == "blueprint.property_name")
            .map(|(_, value)| value);
        let value = arguments
            .iter()
            .find(|(key, _)| key.as_str() == "blueprint.property_value")
            .map(|(_, value)| value);
        if !matches!((property,value),(Some(SemanticValue::Text(p)),Some(SemanticValue::Text(_))) if p=="blueprint.title")
            && !matches!((property,value),(Some(SemanticValue::Text(p)),Some(SemanticValue::Bool(_))) if p=="blueprint.enabled")
        {
            return Ok(None);
        }
    }
    let mut counter = Native {
        bytes: size_of::<SemanticActionRequest>() as u64 + 32,
        empty_map_guard: true,
    };
    for len in [
        43,
        kind.as_str().len(),
        13,
        36,
        path.as_str().len(),
        operation.as_str().len(),
    ] {
        counter
            .string(len)
            .map_err(|_| invalid("common request native overflow"))?;
    }
    for (key, value) in arguments {
        counter
            .string(key.as_str().len())
            .map_err(|_| invalid("common request key overflow"))?;
        counter
            .string(4)
            .map_err(|_| invalid("common request tag overflow"))?;
        if let SemanticValue::Text(text) = value {
            counter
                .string(text.len())
                .map_err(|_| invalid("common request text overflow"))?;
        }
    }
    counter
        .add(
            (11 * (size_of::<cell_semantics::SemanticName>() + size_of::<SemanticValue>())
                + 12 * size_of::<usize>()
                + 256) as u64,
        )
        .map_err(|_| invalid("common request map overflow"))?;
    Ok(Some(counter.bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action_schema_source::{ActionSchemaFlavor, current_source};
    use crate::node_row_source::{
        NodeRecordView, NodeRowSource, RowOverrides, measure_node_reference, measure_node_row,
        measure_pin_reference,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    mod sdk {
        use cell_blueprint_function::*;
        #[blueprint_function(
            id = "combine",
            version = "1.0.0",
            name = "Common field SDK",
            category = "QA",
            pure,
            call = "function",
            deterministic,
            inputs(a(id = "a"), b(id = "b"), c(id = "c")),
            parameters(gain(id = "gain", default = 1.0)),
            outputs(result(id = "result"))
        )]
        fn combine(a: f64, b: f64, c: f64, gain: f64) -> f64 {
            (a + b + c) * gain
        }
        blueprint_library! {id:"org.qa.common.fields",namespace:"89463ea2-158c-48f6-9590-00f0c18f3377",version:"1.0.0",name:"Common fields SDK",functions:[combine]}
        pub(super) fn registered() -> NativeLibrary {
            blueprint_library(
                "common-field-test",
                vec![LibraryTarget::Native, LibraryTarget::Web],
            )
            .unwrap()
        }
    }
    fn fixture(
        sdk_node: bool,
        title: &str,
        geometry: [f32; 4],
    ) -> (
        AssetId,
        Arc<dyn ProjectDomainWorkingState>,
        GraphTarget,
        NodeId,
    ) {
        let mut ids = SequenceIdGenerator::new(97_100_000);
        let asset = ids.generate();
        let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
        let graph = doc.main_graph;
        let definition = doc.attachment.inline_definition_mut().unwrap();
        let node = if sdk_node {
            let library = sdk::registered();
            crate::function_library::create_call(
                definition,
                graph,
                cell_blueprint_function::LibraryCatalogEntry {
                    library: Arc::new(library.spec().clone()),
                    reference: library.exact_ref("combine").unwrap(),
                    package_source: None,
                },
                [geometry[0], geometry[1]],
            )
            .unwrap()
        } else {
            let node = NodeData::new(ids.generate(), NodeTemplate::String);
            let id = node.id;
            definition
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .unwrap()
                .data
                .push_node(node, [geometry[0], geometry[1]]);
            id
        };
        let data = &mut definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data;
        data.nodes.iter_mut().find(|n| n.id == node).unwrap().title = title.into();
        data.presentation.nodes.insert(
            node,
            NodePresentation {
                position: [geometry[0], geometry[1]],
                size: [geometry[2], geometry[3]],
            },
        );
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph,
        };
        let bytes = encode_program(&doc).unwrap();
        let body = open_program(asset, &bytes).unwrap().unwrap();
        (asset, body, target, node)
    }
    fn request(
        asset: AssetId,
        target: GraphTarget,
        node: NodeId,
        field: &str,
        value: SemanticValue,
        revision: u64,
    ) -> SemanticActionRequest {
        let mut ids = SequenceIdGenerator::new(97_200_000);
        SemanticActionRequest {
            request_id: ids.generate(),
            target: node_semantic_ref(asset.into_raw(), target, node),
            operation: name("blueprint.property_set"),
            arguments: BTreeMap::from([
                (
                    name("blueprint.property_name"),
                    SemanticValue::Text(field.into()),
                ),
                (name("blueprint.property_value"), value),
            ]),
            expected_revision: Some(revision),
            dry_run: false,
        }
    }
    fn projection(
        state: &Working,
        target: &SemanticRef,
    ) -> (RecordProjection, NodeImage, [f32; 4], GraphId) {
        let (key, image) = state.image(target).unwrap();
        let fee = state.indexes().payload_fee(key).unwrap();
        let p = fee.projection;
        let geometry = image
            .presentation
            .as_ref()
            .map(|p| [p.position[0], p.position[1], p.size[0], p.size[1]])
            .unwrap();
        (
            RecordProjection {
                record_native: fee.native as u64,
                record_compact: fee.compact_bytes.get() as u64,
                body_native: p.body_native as u64,
                body_compact: p.body_compact as u64,
                geometry_native: p.geometry_native as u64,
                label_compact: p.label_compact as u64,
                title_value_compact: p.title_value_compact as u64,
                enabled_value_compact: p.enabled_value_compact as u64,
                state_enabled_compact: p.state_enabled_compact as u64,
                row_work: p.row_work as u64,
                row_temporary: p.row_temporary as u64,
            },
            image,
            geometry,
            key.0,
        )
    }
    fn refs(
        asset: AssetId,
        target: GraphTarget,
        image: &NodeImage,
    ) -> (ReferenceProjection, ReferenceProjection) {
        let n =
            measure_node_reference(asset.into_raw(), target, image.node.id, |_| Ok::<_, ()>(()))
                .unwrap();
        let p = measure_pin_reference(
            asset.into_raw(),
            target,
            image.node.id,
            image.node.pins[0],
            |_| Ok::<_, ()>(()),
        )
        .unwrap();
        (
            ReferenceProjection {
                native: n.native_bytes,
                compact: n.compact_bytes,
            },
            ReferenceProjection {
                native: p.native_bytes,
                compact: p.compact_bytes,
            },
        )
    }
    fn metadata_extra(
        state: &Working,
        graph: GraphId,
        node: &NodeData,
        geometry: [f32; 4],
    ) -> (crate::node_row_source::NodeRowMetrics, Upper) {
        let actions = current_source(ActionSchemaFlavor::Behavior);
        let source = NodeRowSource {
            document: state.base.asset.into_raw(),
            graph: GraphTarget::Definition {
                definition: state.base.document.definition().id,
                graph,
            },
            node: NodeRecordView::from_author(node),
            geometry,
            selected: false,
            registry: state.base.registry.definition(node.template),
            definition: Some(state.base.document.definition()),
            signature_lookup: None,
            actions: &actions,
            overrides: RowOverrides::default(),
            record_compact_upper: compact_count(node).unwrap(),
        };
        let mut extra = Upper::default();
        let measured = measure_node_row(&source, &crate::schema_environment::layout, |cost| {
            extra.work_units += cost.work_units;
            extra.staged_bytes += cost.staged_bytes;
            extra.resident_bytes += cost.resident_bytes;
            Ok::<_, ()>(())
        })
        .unwrap();
        (measured.metrics(), extra)
    }
    fn assert_codec(proof: CommonFieldProof, result: &ProjectDomainDeltaResult) {
        if result.delta.get("property_noop").is_some() {
            assert!(json_len(&result.delta) as u64 <= proof.noop_bytes);
        } else {
            assert!(json_len(&result.delta) as u64 <= proof.delta_bytes);
        }
        assert!(
            json_len(&result.diff) as u64 + json_len(&result.reverse_diff) as u64
                <= proof.paired_diff_bytes,
            "actual pair={} proof={proof:?}",
            json_len(&result.diff) + json_len(&result.reverse_diff)
        );
    }
    #[test]
    fn title_actual_sdk_and_generic_rows_match_codec_for_utf8_escape_and_geometry() {
        for sdk in [false, true] {
            for old in ["", "old", "旧\"\n\\\u{0}"] {
                for new in ["", "new", "新\"\r\n\\\u{7}", "e\u{301}💡"] {
                    for geometry in [
                        [0., -0., 240., 152.],
                        [
                            f32::from_bits(1),
                            -f32::from_bits(1),
                            f32::from_bits(1),
                            10_000_000.,
                        ],
                    ] {
                        let (asset, body, target, node) = fixture(sdk, old, geometry);
                        let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
                        let action = request(
                            asset,
                            target,
                            node,
                            "blueprint.title",
                            SemanticValue::Text(new.into()),
                            0,
                        );
                        let (m, image, geometry, graph) = projection(state, &action.target);
                        let (node_ref, _) = refs(asset, target, &image);
                        let proof = title(
                            m,
                            node_ref,
                            old.len(),
                            new,
                            geometry,
                            json_len(&action) as u64,
                            0,
                        )
                        .unwrap();
                        let mut changed = image.node.as_ref().clone();
                        changed.title = new.into();
                        let (new_row, _) = metadata_extra(state, graph, &changed, geometry);
                        assert_eq!(proof.new_row_wire, new_row.compact_bytes);
                        assert_eq!(proof.new_row_native, new_row.native_bytes);
                        assert!(proof.fits_document(
                            state.encoded_upper_bound as u64,
                            MAX_BODY_BYTES as u64
                        ));
                        let result = state
                            .prepare_common_field(asset, 0, &action)
                            .unwrap()
                            .unwrap();
                        assert_codec(proof, &result);
                        if old != new {
                            let rows = result
                                .diff
                                .changes
                                .iter()
                                .find_map(|change| {
                                    if let SemanticChange::NodeUpdated { before, after } = change {
                                        Some((before, after))
                                    } else {
                                        None
                                    }
                                })
                                .unwrap();
                            assert_eq!(proof.old_row_wire, json_len(rows.0) as u64);
                            assert_eq!(proof.new_row_wire, json_len(rows.1) as u64);
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn enabled_actual_sdk_all_pin_states_and_noop_max_revision_use_only_reference_protocol() {
        for sdk in [false, true] {
            for new in [false, true] {
                let (asset, body, target, node) =
                    fixture(sdk, "arbitrary original title", [10., 20., 300., 180.]);
                let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
                let action = request(
                    asset,
                    target,
                    node,
                    "blueprint.enabled",
                    SemanticValue::Bool(new),
                    u64::MAX,
                );
                let (m, image, _, _) = projection(state, &action.target);
                let (n, p) = refs(asset, target, &image);
                let proof = enabled(
                    m,
                    n,
                    p,
                    image.node.pins.len(),
                    new,
                    json_len(&action) as u64,
                    u64::MAX,
                )
                .unwrap();
                assert_eq!(proof.old_row_native + proof.new_row_native, 0);
                assert_eq!(
                    proof.record_compact_after,
                    compact_count(&NodeData {
                        enabled: new,
                        ..image.node.as_ref().clone()
                    })
                    .unwrap()
                );
                if new {
                    let result = state
                        .prepare_common_field(asset, u64::MAX, &action)
                        .unwrap()
                        .unwrap();
                    assert_codec(proof, &result);
                    assert!(result.delta.get("property_noop").is_some());
                } else {
                    assert!(
                        state
                            .prepare_common_field(asset, u64::MAX, &action)
                            .is_err()
                    );
                    let action = SemanticActionRequest {
                        expected_revision: Some(0),
                        ..action
                    };
                    let proof = enabled(
                        m,
                        n,
                        p,
                        image.node.pins.len(),
                        false,
                        json_len(&action) as u64,
                        0,
                    )
                    .unwrap();
                    let result = state
                        .prepare_common_field(asset, 0, &action)
                        .unwrap()
                        .unwrap();
                    assert_codec(proof, &result);
                    assert!(
                        result
                            .diff
                            .changes
                            .iter()
                            .all(|change| !matches!(change, SemanticChange::NodeUpdated { .. }))
                    );
                    assert_eq!(result.diff.changes.len(), image.node.pins.len() + 3);
                }
            }
        }
    }
    #[test]
    fn codec_doors_are_independent_and_document_gate_uses_whole_encoded_root() {
        let (asset, body, target, node) = fixture(true, "x", [0., 0., 240., 152.]);
        let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let action = request(
            asset,
            target,
            node,
            "blueprint.title",
            SemanticValue::Text("y".into()),
            0,
        );
        let (m, image, geometry, _) = projection(state, &action.target);
        let (n, _) = refs(asset, target, &image);
        let p = title(m, n, 1, "y", geometry, json_len(&action) as u64, 0).unwrap();
        let at = CommonFieldProof {
            delta_bytes: MAX_DELTA_BYTES as u64,
            paired_diff_bytes: MAX_DIFF_BYTES as u64,
            noop_bytes: MAX_DELTA_BYTES as u64,
            ..p
        };
        assert!(at.fits(MAX_DELTA_BYTES as u64, MAX_DIFF_BYTES as u64));
        for over in [
            CommonFieldProof {
                delta_bytes: at.delta_bytes + 1,
                ..at
            },
            CommonFieldProof {
                paired_diff_bytes: at.paired_diff_bytes + 1,
                ..at
            },
            CommonFieldProof {
                noop_bytes: at.noop_bytes + 1,
                ..at
            },
        ] {
            assert!(!over.fits(MAX_DELTA_BYTES as u64, MAX_DIFF_BYTES as u64));
        }
        let grow = CommonFieldProof {
            record_compact_after: m.record_compact + 1,
            ..p
        };
        assert!(!grow.fits_document(MAX_BODY_BYTES as u64, MAX_BODY_BYTES as u64));
        assert!(p.fits_document(MAX_BODY_BYTES as u64, MAX_BODY_BYTES as u64));
        assert!(grow.document_after(0).is_err());
        assert!(
            title(
                RecordProjection {
                    body_native: 0,
                    ..m
                },
                n,
                1,
                "y",
                geometry,
                1,
                0
            )
            .is_err()
        );
        assert!(
            enabled(
                RecordProjection {
                    state_enabled_compact: 9,
                    ..m
                },
                n,
                n,
                0,
                false,
                1,
                0
            )
            .is_err()
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn borrowed_preflight_has_no_allocations_and_bounds_real_sdk_prepare_peak_and_cumulative() {
        for field in ["blueprint.title", "blueprint.enabled"] {
            let (asset, body, target, node) = fixture(true, "before", [-0., 2.5, 240., 152.]);
            let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
            let value = if field == "blueprint.title" {
                SemanticValue::Text("after \"\n".repeat(70))
            } else {
                SemanticValue::Bool(false)
            };
            let action = request(asset, target, node, field, value, 0);
            let (m, image, geometry, graph) = projection(state, &action.target);
            let (n, p) = refs(asset, target, &image);
            let request_wire = json_len(&action) as u64;
            let value = action
                .arguments
                .iter()
                .find(|(key, _)| key.as_str() == "blueprint.property_value")
                .map(|(_, value)| value)
                .unwrap();
            let (proof, allocations) =
                super::super::super::wire_patch::tests::noalloc_wire_hooks::measured(
                    || match value {
                        SemanticValue::Text(value) => title(
                            m,
                            n,
                            image.node.title.len(),
                            value,
                            geometry,
                            request_wire,
                            0,
                        )
                        .unwrap(),
                        SemanticValue::Bool(value) => {
                            enabled(m, n, p, image.node.pins.len(), *value, request_wire, 0)
                                .unwrap()
                        }
                        _ => unreachable!(),
                    },
                );
            assert_eq!(allocations, 0);
            let mut extra = Upper::default();
            if field == "blueprint.title" {
                let (_, old) = metadata_extra(state, graph, &image.node, geometry);
                let mut after = image.node.as_ref().clone();
                let SemanticValue::Text(title) =
                    &action.arguments[&name("blueprint.property_value")]
                else {
                    unreachable!()
                };
                after.title = title.clone();
                let (_, new) = metadata_extra(state, graph, &after, geometry);
                extra.work_units = old.work_units + new.work_units;
                extra.staged_bytes = old.staged_bytes + new.staged_bytes;
            }
            // 父层实际persistent路径费用在正式接线另加；本测试给现已验证的路径上界。
            let paths = state
                .indexes()
                .existing_field_paths_upper(image.node.pins.len())
                .unwrap();
            extra.work_units += paths * 4;
            extra.staged_bytes += paths * 4;
            extra.resident_bytes += paths * 4;
            let upper = proof
                .upper(request_native(&action).unwrap().unwrap(), extra)
                .unwrap();
            let (result, peak, cumulative) =
                super::super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(
                    || {
                        state
                            .prepare_common_field(asset, 0, &action)
                            .unwrap()
                            .unwrap()
                    },
                );
            assert_codec(proof, &result);
            assert!(
                peak as u64 <= upper.staged_bytes,
                "{field} peak={peak} upper={upper:?}"
            );
            assert!(
                cumulative as u64 <= upper.staged_bytes,
                "{field} cumulative={cumulative} upper={upper:?}"
            );
            assert!(request_native(&action).unwrap().unwrap() >= native(&action, true).unwrap());
            println!(
                "COMMON_FIELD {field} delta={} pair={} peak={peak} cumulative={cumulative} upper={upper:?}",
                json_len(&result.delta),
                json_len(&result.diff) + json_len(&result.reverse_diff)
            );
        }
    }
}
