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
#[allow(dead_code)] // Complete JSON/schema value grammar; non-Text variants are also exercised in tests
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

mod behavior_ops;
mod catalog_and_flavors;
mod metering_and_emit;
mod raw_and_project_ops;

#[allow(unused_imports)]
use behavior_ops::*;
#[allow(unused_imports)]
use catalog_and_flavors::*;
#[allow(unused_imports)]
use metering_and_emit::*;
#[allow(unused_imports)]
use raw_and_project_ops::*;

pub(crate) use catalog_and_flavors::{current_source, raw_action_source};
pub(crate) use metering_and_emit::{
    ActionSchemaMetrics, SchemaBuildError, SchemaContainerLayout,
    SchemaMapLayout, SchemaPreparationCost, materialize_action_schema, measure_action,
    measure_action_schema,
};
pub(crate) use raw_and_project_ops::blueprint_node_kind;

#[cfg(test)]
mod tests;
