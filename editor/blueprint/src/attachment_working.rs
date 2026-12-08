//! 蓝图附件工作态门面：定义 AttachmentWorking、SlotEdit 与基础成本计算，并拆分槽位操作、槽位报价与宿主报价子模块。

//! Host-owned Attachment root. Inline code is the indexed Definition; Shared
//! retains only its reference. A Slot map update copies the paths for the actual
//! variable/binding and target reverse index; no second Slot DTO is retained.
use crate::BlueprintWorkingDefinition;
use blueprint_definition::author_collections::PersistentAuthorMap as Map;
use blueprint_definition::{
    AuthorValue, BehaviorAttachment, BehaviorSlot, BehaviorSlotId, BehaviorSource, BindingId,
    DefinitionId, VariableId,
};
use cell_id::CellId;
use cell_project::{
    ProjectCommandError, ProjectDomainAssetReference as Resource, ProjectErrorCode,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

fn invalid(msg: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, msg)
}
fn budget(msg: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, msg)
}
#[derive(Clone)]
enum Code {
    Inline(BlueprintWorkingDefinition),
    Shared {
        resource: Resource,
        definition: DefinitionId,
    },
}
#[derive(Clone)]
pub struct AttachmentWorking<L> {
    owner: db::AssetId,
    slot: BehaviorSlotId,
    code: Code,
    initial: Map<VariableId, Row<AuthorValue>>,
    resources: Map<BindingId, Row<Resource>>,
    targets: Map<BindingId, Row<L>>,
    by_target: Map<CellId, Map<BindingId, ()>>,
    initial_by_binding: Map<BindingId, Map<VariableId, ()>>,
    key: fn(&L) -> CellId,
    slot_bytes: u64,
    slot_native: u64,
    slot_text: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "field", deny_unknown_fields)]
pub enum SlotEdit<L> {
    Initial {
        id: VariableId,
        before: Option<AuthorValue>,
        after: Option<AuthorValue>,
    },
    Resource {
        id: BindingId,
        before: Option<Resource>,
        after: Option<Resource>,
    },
    Target {
        id: BindingId,
        before: Option<L>,
        after: Option<L>,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct SlotWitness {
    pub path: Vec<String>,
    pub before: Option<serde_json::Value>,
    pub after: Option<serde_json::Value>,
}
impl<L: Serialize> SlotEdit<L> {
    pub fn witness(&self) -> Result<SlotWitness, ProjectCommandError> {
        fn make<T: Serialize>(
            map: &str,
            id: impl std::fmt::Display,
            before: &Option<T>,
            after: &Option<T>,
        ) -> Result<SlotWitness, ProjectCommandError> {
            let value = |v: &T| serde_json::to_value(v).map_err(|e| invalid(e.to_string()));
            Ok(SlotWitness {
                path: vec![
                    "attachment".into(),
                    "slot".into(),
                    map.into(),
                    id.to_string(),
                ],
                before: before.as_ref().map(value).transpose()?,
                after: after.as_ref().map(value).transpose()?,
            })
        }
        match self {
            Self::Initial { id, before, after } => make("initial_values", id, before, after),
            Self::Resource { id, before, after } => make("resources", id, before, after),
            Self::Target { id, before, after } => make("targets", id, before, after),
        }
    }
}
fn dupe() -> ProjectCommandError {
    invalid("duplicate, stale or empty slot record")
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b).ok_or_else(|| budget("slot size overflow"))
}
fn native_value(v: &AuthorValue, depth: usize) -> Result<u64, ProjectCommandError> {
    if depth > 128 {
        return Err(budget("slot value depth"));
    }
    use AuthorValue::*;
    match v {
        String(v) | Text(v) | Name(v) => add(v.capacity() as u64, 64),
        Array { items, .. } => {
            let n = items
                .capacity()
                .checked_mul(size_of::<AuthorValue>())
                .ok_or_else(|| budget("slot array capacity"))?;
            items
                .iter()
                .try_fold(n as u64 + 64, |n, v| add(n, native_value(v, depth + 1)?))
        }
        Struct { fields, .. } => {
            // Pinned Rust BTree stores up to 11 inline entries and 12 edges per
            // node. Counting one node per field also covers a singleton root.
            let one = 11 * (size_of::<blueprint_definition::FieldId>() + size_of::<AuthorValue>())
                + 12 * size_of::<usize>()
                + 256;
            let n = fields
                .len()
                .checked_mul(one)
                .ok_or_else(|| budget("slot struct capacity"))?;
            fields
                .values()
                .try_fold(n as u64, |n, v| add(n, native_value(v, depth + 1)?))
        }
        Integer(_)
        | Number(_)
        | Boolean(_)
        | Color(_)
        | Vector(_)
        | Binding(_)
        | None
        | Enum { .. } => Ok(0),
    }
}
fn resource_native(r: &Resource) -> Result<u64, ProjectCommandError> {
    Ok(match &r.expected_kind {
        Some(db::AssetKind::Custom(s)) => add(s.capacity() as u64, 64)?,
        _ => 0,
    })
}
// The standalone pretty representation of a record value plus indentation in
// the host's attachment.slot.map. Quotes/colon/commas and empty transitions
// use a conservative per-row upper, never a body serialization.
fn pretty_at<T: Serialize>(value: &T, indent: u64) -> Result<u64, ProjectCommandError> {
    struct Measure(u64, u64);
    impl std::io::Write for Measure {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let bytes =
                buf.len() as u64 + self.1 * buf.iter().filter(|&&b| b == b'\n').count() as u64;
            self.0 = self
                .0
                .checked_add(bytes)
                .ok_or(std::io::ErrorKind::InvalidData)?;
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut n = Measure(0, indent);
    serde_json::to_writer_pretty(&mut n, value).map_err(|e| invalid(e.to_string()))?;
    Ok(n.0)
}
fn map_row<K, V>() -> Result<u64, ProjectCommandError> {
    Map::<K, V>::default()
        .insert_value_upper()
        .map(|v| v.retained_shallow_bytes)
        .map_err(|_| budget("slot map row allocation"))
}
#[derive(Clone, Copy)]
struct Cost {
    shape: crate::BlueprintDefinitionWitnessShape,
    text: u64,
    wire: u64,
    native: u64,
}
#[derive(Clone)]
struct Row<V> {
    value: V,
    cost: Cost,
}
fn cost<K: Copy + std::fmt::Display, V: Serialize>(
    key: K,
    value: &V,
    extra: u64,
) -> Result<Cost, ProjectCommandError> {
    Ok(Cost {
        shape: crate::BlueprintDefinitionWitnessShape::from_value(value)?,
        text: 0,
        wire: add(add(key.to_string().len() as u64, 14)?, pretty_at(value, 8)?)?,
        native: add(map_row::<K, Row<V>>()?, extra)?,
    })
}

mod host_quotes;
mod slot_ops;
mod slot_quotes;

pub use host_quotes::{HostCheckQuote, HostUpper};
use host_quotes::{fee_locator, initial_binding, sum_upper, visit_new_host_records};
pub use slot_ops::SlotEffect;
use slot_ops::exact;
pub use slot_quotes::{SlotQuote, first_handler_seed};
use slot_quotes::mul_bound;

#[cfg(test)]
#[path = "attachment_working_tests.rs"]
mod tests;

#[path = "attachment_working/sequence_host.rs"]
mod sequence_host;
pub use sequence_host::sequence_final_scratch_upper;
