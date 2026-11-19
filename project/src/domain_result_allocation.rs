//! 已有闭合领域返回值的原生留存投影；只借用计数，不编码/克隆或授存储信用。
//! Vec/String使用受控结果的实际capacity；BTree沿现有固定Rust容器证明。
use crate::reference_format::native_allocation::Native;
use crate::{ProjectChange, ProjectChangeSet, ProjectCommandError};
use cell_semantics::*;
use std::mem::size_of;

// 锁定serde_json的Number必须是不拥有堆的inline数值；arbitrary_precision
// 会令其拥有String，在Native/Wasm均须先重审闭合计量而非默默漏记该堆。
const _: () = assert!(!std::mem::needs_drop::<serde_json::Number>());

type Result<T> = std::result::Result<T, ProjectCommandError>;
fn overflow() -> ProjectCommandError {
    crate::reference_format::budget("closed domain result allocation projection")
}
#[derive(Clone, Copy, Default)]
pub(crate) struct Projection {
    pub(crate) bytes: u64,
    pub(crate) work: u64,
}
struct Walk {
    native: Native,
    work: u64,
    visits: u64,
    references: u64,
}
impl Walk {
    fn new() -> Self {
        Self {
            native: Native(0),
            work: 0,
            visits: 0,
            references: 0,
        }
    }
    fn visit(&mut self, depth: u16) -> Result<()> {
        self.visits = self.visits.checked_add(1).ok_or_else(overflow)?;
        if depth > 128 || self.visits > 16_000_000 {
            return Err(overflow());
        }
        self.work = self.work.checked_add(1).ok_or_else(overflow)?;
        Ok(())
    }
    fn string(&mut self, value: &String) -> Result<()> {
        self.work = self
            .work
            .checked_add(value.len() as u64)
            .ok_or_else(overflow)?;
        self.native
            .add(
                (value.capacity() as u64)
                    .checked_add(32)
                    .ok_or_else(overflow)?,
            )
            .ok_or_else(overflow)
    }
    fn name(&mut self, value: &SemanticName) -> Result<()> {
        self.work = self
            .work
            .checked_add(value.as_str().len() as u64)
            .ok_or_else(overflow)?;
        // 闭合producer以borrowed/canonical字符串创建或Clone这些私有String。
        // 不能窥其capacity；双len与既有固定余量覆盖受控格式化/克隆，不接受任意allocator沙箱承诺。
        self.native.text(value.as_str()).ok_or_else(overflow)?;
        self.native.text(value.as_str()).ok_or_else(overflow)
    }
    fn vector<T>(&mut self, capacity: usize) -> Result<()> {
        if capacity == 0 {
            return Ok(());
        }
        self.native.vector::<T>(capacity).ok_or_else(overflow)
    }
    fn boxed<T>(&mut self) -> Result<()> {
        self.native
            .add(
                (size_of::<T>() as u64)
                    .checked_add(32)
                    .ok_or_else(overflow)?,
            )
            .ok_or_else(overflow)
    }
    fn reference(&mut self, value: &SemanticRef, depth: u16) -> Result<()> {
        self.visit(depth)?;
        self.references = self.references.checked_add(1).ok_or_else(overflow)?;
        let SemanticRef { kind, identity } = value;
        self.name(kind)?;
        match identity {
            SemanticIdentity::Persistent { id: _ } => {}
            SemanticIdentity::Runtime { session: _, local } => self.string(local)?,
            SemanticIdentity::DocumentPath { document: _, path } => {
                self.work = self
                    .work
                    .checked_add(path.as_str().len() as u64)
                    .ok_or_else(overflow)?;
                self.native.text(path.as_str()).ok_or_else(overflow)?;
                self.native.text(path.as_str()).ok_or_else(overflow)?;
            }
        }
        Ok(())
    }
    fn request(&mut self, request: &SemanticActionRequest) -> Result<()> {
        self.visit(0)?;
        // 穷举原请求：身份、revision和dry_run均为inline字段，由完整struct计量。
        let SemanticActionRequest {
            request_id: _,
            target,
            operation,
            arguments,
            expected_revision: _,
            dry_run: _,
        } = request;
        self.work = self
            .work
            .checked_add(size_of::<SemanticActionRequest>() as u64)
            .ok_or_else(overflow)?;
        self.reference(target, 1)?;
        self.name(operation)?;
        self.native
            .tree::<SemanticName, SemanticValue>(arguments.len())
            .ok_or_else(overflow)?;
        for (name, value) in arguments {
            self.name(name)?;
            self.value(value, 1)?;
        }
        Ok(())
    }
    fn value(&mut self, value: &SemanticValue, depth: u16) -> Result<()> {
        self.visit(depth)?;
        match value {
            SemanticValue::Null
            | SemanticValue::Bool(_)
            | SemanticValue::Integer(_)
            | SemanticValue::Number(_) => {}
            SemanticValue::Text(text) => self.string(text)?,
            SemanticValue::List(values) => {
                self.vector::<SemanticValue>(values.capacity())?;
                for v in values {
                    self.value(v, depth + 1)?;
                }
            }
            SemanticValue::Object(values) => {
                self.native
                    .tree::<SemanticName, SemanticValue>(values.len())
                    .ok_or_else(overflow)?;
                for (key, v) in values {
                    self.name(key)?;
                    self.value(v, depth + 1)?;
                }
            }
            SemanticValue::Reference(reference) => {
                self.boxed::<SemanticRef>()?;
                self.reference(reference, depth + 1)?;
            }
        }
        Ok(())
    }
    fn schema(&mut self, schema: &SemanticValueSchema, depth: u16) -> Result<()> {
        self.visit(depth)?;
        let SemanticValueSchema {
            kind: _,
            required: _,
            minimum: _,
            maximum: _,
            allowed,
            item,
        } = schema;
        self.vector::<SemanticValue>(allowed.capacity())?;
        for value in allowed {
            self.value(value, depth + 1)?;
        }
        if let Some(item) = item {
            self.boxed::<SemanticValueSchema>()?;
            self.schema(item, depth + 1)?;
        }
        Ok(())
    }
    fn action(&mut self, action: &SemanticActionDescriptor, depth: u16) -> Result<()> {
        self.visit(depth)?;
        let SemanticActionDescriptor {
            operation,
            label,
            description,
            parameters,
            permission,
            risk: _,
            reversible: _,
        } = action;
        self.name(operation)?;
        self.string(label)?;
        if let Some(text) = description {
            self.string(text)?;
        }
        self.vector::<SemanticParameter>(parameters.capacity())?;
        for parameter in parameters {
            let SemanticParameter {
                name,
                label,
                description,
                schema,
            } = parameter;
            self.name(name)?;
            self.string(label)?;
            if let Some(text) = description {
                self.string(text)?;
            }
            self.schema(schema, depth + 1)?;
        }
        if let Some(permission) = permission {
            self.name(permission)?;
        }
        Ok(())
    }
    fn relation(&mut self, relation: &SemanticRelation, depth: u16) -> Result<()> {
        self.visit(depth)?;
        let SemanticRelation {
            kind,
            source,
            target,
            label,
        } = relation;
        self.name(kind)?;
        self.reference(source, depth + 1)?;
        self.reference(target, depth + 1)?;
        if let Some(label) = label {
            self.string(label)?;
        }
        Ok(())
    }
    fn node(&mut self, node: &SemanticNode, depth: u16) -> Result<()> {
        self.visit(depth)?;
        let SemanticNode {
            reference,
            kind,
            label,
            description,
            state,
            properties,
            relations,
            affordances,
            origin,
        } = node;
        self.reference(reference, depth + 1)?;
        self.name(kind)?;
        self.string(label)?;
        if let Some(text) = description {
            self.string(text)?;
        }
        let SemanticState {
            enabled: _,
            selected: _,
            focused: _,
            expanded: _,
            read_only: _,
            status,
        } = state;
        if let Some(status) = status {
            self.name(status)?;
        }
        self.native
            .tree::<SemanticName, SemanticProperty>(properties.len())
            .ok_or_else(overflow)?;
        for (name, property) in properties {
            let SemanticProperty {
                value,
                mutable: _,
                sensitive: _,
            } = property;
            self.name(name)?;
            self.value(value, depth + 1)?;
        }
        self.vector::<SemanticRelation>(relations.capacity())?;
        for relation in relations {
            self.relation(relation, depth + 1)?;
        }
        self.vector::<SemanticActionDescriptor>(affordances.capacity())?;
        for action in affordances {
            self.action(action, depth + 1)?;
        }
        if let Some(origin) = origin {
            let SemanticOrigin {
                source_kind,
                document: _,
                path,
                span: _,
            } = origin;
            self.name(source_kind)?;
            if let Some(path) = path {
                self.string(path)?;
            }
        }
        Ok(())
    }
    fn diff(&mut self, diff: &SemanticDiff, depth: u16) -> Result<()> {
        self.visit(depth)?;
        let SemanticDiff { changes } = diff;
        self.vector::<SemanticChange>(changes.capacity())?;
        for change in changes {
            match change {
                SemanticChange::NodeUpdated { before, after } => {
                    self.boxed::<SemanticNode>()?;
                    self.node(before, depth + 1)?;
                    self.boxed::<SemanticNode>()?;
                    self.node(after, depth + 1)?;
                }
                SemanticChange::NodeAdded { node } => {
                    self.boxed::<SemanticNode>()?;
                    self.node(node, depth + 1)?;
                }
                SemanticChange::NodeRemoved { target }
                | SemanticChange::NodeEnabledChanged { target, .. } => {
                    // Bool payloads are inline in the already charged change vector.
                    self.reference(target, depth + 1)?
                }
                SemanticChange::PropertyChanged {
                    target,
                    property,
                    before,
                    after,
                } => {
                    self.reference(target, depth + 1)?;
                    self.name(property)?;
                    for value in [before, after].into_iter().flatten() {
                        self.value(value, depth + 1)?;
                    }
                }
                SemanticChange::RelationAdded { relation }
                | SemanticChange::RelationRemoved { relation } => {
                    self.relation(relation, depth + 1)?
                }
            }
        }
        Ok(())
    }
    fn json(&mut self, value: &serde_json::Value, depth: u16) -> Result<()> {
        self.visit(depth)?;
        match value {
            serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {
            }
            serde_json::Value::String(text) => self.string(text)?,
            serde_json::Value::Array(values) => {
                self.vector::<serde_json::Value>(values.capacity())?;
                for v in values {
                    self.json(v, depth + 1)?;
                }
            }
            serde_json::Value::Object(values) => {
                // workspace未启preserve_order；变布局必须显式重审此闭合容器。
                const _: () = assert!(
                    size_of::<serde_json::Map<String, serde_json::Value>>()
                        == size_of::<std::collections::BTreeMap<String, serde_json::Value>>()
                );
                self.native
                    .tree::<String, serde_json::Value>(values.len())
                    .ok_or_else(overflow)?;
                for (k, v) in values {
                    self.string(k)?;
                    self.json(v, depth + 1)?;
                }
            }
        }
        Ok(())
    }
    fn finish(self) -> Projection {
        Projection {
            bytes: self.native.0,
            work: self.work,
        }
    }
}
/// 原已验证Action移入Arc的新增留存；不克隆字符串，不计原Request的其它字段。
pub(crate) fn action_request(request: &SemanticActionRequest) -> Result<Projection> {
    let mut walk = Walk::new();
    walk.request(request)?;
    // Arc强/弱引用头、完整inline payload以及allocation对齐单列。
    walk.native
        .add(
            (size_of::<SemanticActionRequest>() as u64)
                .checked_add(2 * size_of::<usize>() as u64)
                .and_then(|bytes| bytes.checked_add(32))
                .ok_or_else(overflow)?,
        )
        .ok_or_else(overflow)?;
    Ok(walk.finish())
}

/// 当前validator仍遍历原请求与完整Reference；缓存不免除这项工作。
pub(crate) fn action_validation_work(
    request: &SemanticActionRequest,
    source_rows: u64,
) -> Result<u64> {
    let mut walk = Walk::new();
    walk.request(request)?;
    // 固定BTree每层至多11个KV比较；二叉深度是其层数的保守上界。
    // 每次完整持久ID比较按16字节，不依赖memcmp提前退出。
    let levels = u64::from(u64::BITS - source_rows.leading_zeros()).max(1);
    let lookups = walk
        .references
        .checked_mul(levels)
        .and_then(|n| n.checked_mul(11 * 16))
        .ok_or_else(overflow)?;
    walk.work.checked_add(lookups).ok_or_else(overflow)
}
pub(crate) fn delta(value: &serde_json::Value) -> Result<Projection> {
    let mut walk = Walk::new();
    walk.json(value, 0)?;
    Ok(walk.finish())
}
pub(crate) fn semantic_diff(diff: &SemanticDiff) -> Result<Projection> {
    let mut walk = Walk::new();
    walk.diff(diff, 0)?;
    Ok(walk.finish())
}
pub(crate) fn diffs(change: &ProjectChangeSet) -> Result<Projection> {
    let mut walk = Walk::new();
    for changes in [change.forward_changes(), change.reverse_changes()] {
        for change in changes {
            match change {
                ProjectChange::Semantic {
                    asset: _,
                    diff,
                    before_author_revision: _,
                    after_author_revision: _,
                } => walk.diff(diff, 0)?,
                ProjectChange::WorkingCopyChanged { asset: _, dirty: _ } => {}
                _ => {
                    return Err(crate::reference_format::invalid(
                        "domain-only replay produced unrelated author changes",
                    ));
                }
            }
        }
    }
    // 精确constructor内计局部shell；不把固定常数冒充双label/requirements。
    let shell = change.domain_replay_shell_allocation().ok_or_else(|| {
        crate::reference_format::invalid("domain replay shell has unrelated ownership")
    })?;
    walk.native.add(shell).ok_or_else(overflow)?;
    walk.work = walk.work.checked_add(shell).ok_or_else(overflow)?;
    Ok(walk.finish())
}

/// 仅用于N已完成独立构造且alias成功后的真正新增保留。原N构造的完整
/// Projection必须在alias前另行保存，用于全部work/stage；这里不重估临时费用。
pub(crate) fn shared_diff_shell(change: &ProjectChangeSet) -> Result<Projection> {
    let bytes = change
        .shared_domain_replay_shell_allocation()
        .ok_or_else(|| {
            crate::reference_format::invalid("shared domain replay shell has unrelated ownership")
        })?;
    Ok(Projection { bytes, work: bytes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    fn request() -> SemanticActionRequest {
        SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: SemanticRef {
                kind: "qa.node".parse().unwrap(),
                identity: SemanticIdentity::Runtime {
                    session: cell_id::SystemIdGenerator.generate(),
                    local: "node".into(),
                },
            },
            operation: "qa.edit".parse().unwrap(),
            arguments: std::collections::BTreeMap::from([(
                "qa.values".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::Text("same".into())]),
            )]),
            expected_revision: Some(3),
            dry_run: false,
        }
    }
    #[test]
    fn cached_action_charges_original_nested_capacity_and_arc_payload_before_move() {
        let mut request = request();
        let wire = serde_json::to_vec(&request).unwrap();
        let old = action_request(&request).unwrap();
        let SemanticIdentity::Runtime { local, .. } = &mut request.target.identity else {
            unreachable!()
        };
        local.reserve(8192);
        let SemanticValue::List(values) = request.arguments.values_mut().next().unwrap() else {
            unreachable!()
        };
        values.reserve(1024);
        let SemanticValue::Text(text) = &mut values[0] else {
            unreachable!()
        };
        text.reserve(65_536);
        assert_eq!(serde_json::to_vec(&request).unwrap(), wire);
        let actual = action_request(&request).unwrap();
        assert!(
            actual.bytes >= old.bytes + 8192 + 65_536 + 1024 * size_of::<SemanticValue>() as u64
        );
        assert_eq!(actual.work, old.work);
        assert!(
            actual.bytes
                >= size_of::<SemanticActionRequest>() as u64 + 2 * size_of::<usize>() as u64
        );
    }
    #[test]
    fn retained_action_validator_counts_every_nested_reference_and_lookup_depth() {
        let mut request = request();
        let shallow = action_validation_work(&request, 1).unwrap();
        let deep = action_validation_work(&request, 1024).unwrap();
        assert!(deep > shallow);
        let SemanticValue::List(values) = request.arguments.values_mut().next().unwrap() else {
            unreachable!()
        };
        values.push(SemanticValue::Object(std::collections::BTreeMap::from([(
            "qa.reference".parse().unwrap(),
            SemanticValue::Reference(Box::new(request.target.clone())),
        )])));
        let two_shallow = action_validation_work(&request, 1).unwrap();
        let two_deep = action_validation_work(&request, 1024).unwrap();
        assert_eq!(two_deep - two_shallow, 2 * (deep - shallow));
    }
    fn projected_diff(diff: &SemanticDiff) -> Projection {
        let mut walk = Walk::new();
        walk.diff(diff, 0).unwrap();
        walk.finish()
    }
    #[test]
    fn equal_wire_json_values_charge_their_actual_string_and_vector_spare_capacity() {
        let mut value =
            serde_json::json!({"text":"payload","array":[1,2,3],"nested":{"name":"same"}});
        let wire = serde_json::to_vec(&value).unwrap();
        let old = delta(&value).unwrap();
        let serde_json::Value::String(text) = &mut value["text"] else {
            panic!("text");
        };
        text.reserve(65_536);
        value["array"].as_array_mut().unwrap().reserve(1024);
        let serde_json::Value::String(name) = &mut value["nested"]["name"] else {
            panic!("nested text");
        };
        name.reserve(8192);
        assert_eq!(serde_json::to_vec(&value).unwrap(), wire);
        let actual = delta(&value).unwrap();
        assert!(
            actual.bytes
                >= old.bytes + 65_536 + 8192 + 1024 * size_of::<serde_json::Value>() as u64
        );
        assert_eq!(
            actual.work, old.work,
            "unchanged logical strings/items are still the same work projection"
        );
    }
    #[test]
    fn enabled_delta_charges_its_owned_reference_and_inline_bools() {
        let target = SemanticRef::runtime(
            "qa.node".parse().unwrap(),
            SemanticSessionId::from_raw(cell_id::CellId::from_bytes([5; 16]).unwrap()),
            "runtime-target",
        );
        let mut diff = SemanticDiff {
            changes: vec![SemanticChange::NodeEnabledChanged {
                target: target.clone(),
                before: false,
                after: true,
            }],
        };
        let actual = projected_diff(&diff);
        let reference_only = projected_diff(&SemanticDiff {
            changes: vec![SemanticChange::NodeRemoved { target }],
        });
        assert_eq!(
            actual.bytes, reference_only.bytes,
            "bools fit the charged enum allocation"
        );
        assert_eq!(actual.work, reference_only.work);
        let wire = serde_json::to_vec(&diff).unwrap();
        let SemanticChange::NodeEnabledChanged { target, .. } = &mut diff.changes[0] else {
            unreachable!()
        };
        let SemanticIdentity::Runtime { local, .. } = &mut target.identity else {
            unreachable!()
        };
        local.reserve(8192);
        assert_eq!(serde_json::to_vec(&diff).unwrap(), wire);
        assert!(projected_diff(&diff).bytes >= actual.bytes + 8192);
    }
    #[test]
    fn equal_wire_semantic_diffs_charge_nested_boxes_strings_and_vector_capacity() {
        let reference = SemanticRef::persistent(
            "qa.node".parse().unwrap(),
            cell_id::CellId::from_bytes([3; 16]).unwrap(),
        );
        let relation = SemanticRelation {
            kind: "qa.child".parse().unwrap(),
            source: reference.clone(),
            target: reference.clone(),
            label: Some("edge".into()),
        };
        let value = SemanticValue::Object(std::collections::BTreeMap::from([(
            "qa.values".parse().unwrap(),
            SemanticValue::List(vec![
                SemanticValue::Text("same".into()),
                SemanticValue::Reference(Box::new(reference.clone())),
            ]),
        )]));
        let node = SemanticNode {
            reference: reference.clone(),
            kind: "qa.node".parse().unwrap(),
            label: "label".into(),
            description: Some("description".into()),
            state: SemanticState {
                status: Some("qa.ready".parse().unwrap()),
                ..Default::default()
            },
            properties: std::collections::BTreeMap::from([(
                "qa.property".parse().unwrap(),
                SemanticProperty {
                    value: value.clone(),
                    mutable: true,
                    sensitive: false,
                },
            )]),
            relations: vec![relation.clone()],
            affordances: vec![SemanticActionDescriptor {
                operation: "qa.edit".parse().unwrap(),
                label: "edit".into(),
                description: Some("help".into()),
                parameters: vec![SemanticParameter {
                    name: "qa.argument".parse().unwrap(),
                    label: "arg".into(),
                    description: Some("parameter help".into()),
                    schema: SemanticValueSchema {
                        allowed: vec![value.clone()],
                        item: Some(Box::new(SemanticValueSchema::of_kind(
                            SemanticValueKind::Text,
                        ))),
                        ..Default::default()
                    },
                }],
                permission: Some("qa.edit".parse().unwrap()),
                risk: ActionRisk::Reversible,
                reversible: true,
            }],
            origin: Some(SemanticOrigin {
                source_kind: "qa.source".parse().unwrap(),
                document: None,
                path: Some("path".into()),
                span: None,
            }),
        };
        let mut diff = SemanticDiff {
            changes: vec![
                SemanticChange::NodeAdded {
                    node: Box::new(node.clone()),
                },
                SemanticChange::NodeUpdated {
                    before: Box::new(node.clone()),
                    after: Box::new(node),
                },
                SemanticChange::NodeRemoved {
                    target: reference.clone(),
                },
                SemanticChange::PropertyChanged {
                    target: reference.clone(),
                    property: "qa.property".parse().unwrap(),
                    before: Some(value.clone()),
                    after: Some(value),
                },
                SemanticChange::RelationAdded {
                    relation: relation.clone(),
                },
                SemanticChange::RelationRemoved { relation },
                SemanticChange::NodeEnabledChanged {
                    target: reference.clone(),
                    before: false,
                    after: true,
                },
            ],
        };
        let wire = serde_json::to_vec(&diff).unwrap();
        let old = projected_diff(&diff);
        diff.changes.reserve(128);
        let SemanticChange::NodeAdded { node } = &mut diff.changes[0] else {
            panic!("node");
        };
        node.label.reserve(65_536);
        node.affordances[0].parameters.reserve(16);
        node.affordances[0].parameters[0]
            .description
            .as_mut()
            .unwrap()
            .reserve(8192);
        node.affordances[0].parameters[0].schema.allowed.reserve(32);
        assert_eq!(serde_json::to_vec(&diff).unwrap(), wire);
        let actual = projected_diff(&diff);
        assert!(
            actual.bytes
                >= old.bytes
                    + 65_536
                    + 8192
                    + 128 * size_of::<SemanticChange>() as u64
                    + 16 * size_of::<SemanticParameter>() as u64
                    + 32 * size_of::<SemanticValue>() as u64
        );
        assert_eq!(actual.work, old.work);
    }
}
