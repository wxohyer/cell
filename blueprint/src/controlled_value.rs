//! Frozen definition-qualified types and immutable, checked composite values.
use crate::{FrozenResourceRef, Value, ValueType};
use blueprint_definition::{DefinitionId, FieldId, TypeId, VariantId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct DefinitionSourceKey {
    pub resource: FrozenResourceRef,
    pub definition: DefinitionId,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct TypeKey {
    pub source: DefinitionSourceKey,
    pub id: TypeId,
}
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledStructField {
    pub name: String,
    pub data_type: ValueType,
}
#[derive(Clone, Debug, PartialEq)]
pub enum CompiledTypeDeclaration {
    Array {
        element: ValueType,
        max_items: u32,
    },
    Struct {
        fields: BTreeMap<FieldId, CompiledStructField>,
    },
    Enum {
        variants: BTreeMap<VariantId, String>,
    },
}
pub type TypeTable = BTreeMap<TypeKey, CompiledTypeDeclaration>;
#[derive(Clone, Copy, Debug)]
pub struct ValueVisitLimits {
    pub bytes: usize,
    pub nodes: usize,
    pub depth: usize,
}
impl Default for ValueVisitLimits {
    fn default() -> Self {
        Self {
            bytes: 1024 * 1024,
            nodes: 16384,
            depth: 32,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ValueVisitCost {
    /// Retained value/reference structure; excludes issuer-owned payload.
    pub bytes: usize,
    /// Bytes processing length, counted once per visited alias, not allocation.
    pub logical_bytes: usize,
    pub nodes: usize,
    pub depth: usize,
}

#[derive(Clone, PartialEq)]
pub struct TypedArrayValue {
    ty: TypeKey,
    items: Arc<[Value]>,
    cost: ValueVisitCost,
}
#[derive(Clone, PartialEq)]
pub struct TypedStructValue {
    ty: TypeKey,
    fields: BTreeMap<FieldId, Value>,
    cost: ValueVisitCost,
}
#[derive(Clone, PartialEq)]
pub struct TypedEnumValue {
    ty: TypeKey,
    variant: VariantId,
    cost: ValueVisitCost,
}
impl std::fmt::Debug for TypedArrayValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypedArrayValue")
            .field("ty", &self.ty)
            .field("items", &self.items.len())
            .finish()
    }
}
impl std::fmt::Debug for TypedStructValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypedStructValue")
            .field("ty", &self.ty)
            .field("fields", &self.fields.len())
            .finish()
    }
}
impl std::fmt::Debug for TypedEnumValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypedEnumValue")
            .field("ty", &self.ty)
            .field("variant", &self.variant)
            .finish()
    }
}
impl TypedArrayValue {
    pub fn ty(&self) -> TypeKey {
        self.ty
    }
    pub fn items(&self) -> &[Value] {
        &self.items
    }
    pub fn cost(&self) -> ValueVisitCost {
        self.cost
    }
    pub fn new(table: &TypeTable, ty: TypeKey, items: Vec<Value>) -> Result<Arc<Self>, String> {
        match table.get(&ty) {
            Some(CompiledTypeDeclaration::Array { max_items, .. })
                if items.len() <= *max_items as usize && items.len() <= 4096 => {}
            _ => return Err("array type/bound is invalid".into()),
        }
        preflight_children(items.iter())?;
        let value = Self {
            ty,
            items: items.into(),
            cost: Default::default(),
        };
        let mut value = Arc::new(value);
        let root = Value::Array(value.clone());
        let cost = validate_typed_value(table, ValueType::Typed(ty), &root, Default::default())?;
        drop(root);
        Arc::get_mut(&mut value)
            .expect("temporary root dropped before cost assignment")
            .cost = cost;
        Ok(value)
    }
    pub fn with_item(
        &self,
        table: &TypeTable,
        index: usize,
        value: Value,
    ) -> Result<Arc<Self>, String> {
        if index >= self.items.len() {
            return Err("array index out of bounds".into());
        }
        let mut items = self.items.to_vec();
        items[index] = value;
        Self::new(table, self.ty, items)
    }
}
impl TypedStructValue {
    pub fn ty(&self) -> TypeKey {
        self.ty
    }
    pub fn fields(&self) -> &BTreeMap<FieldId, Value> {
        &self.fields
    }
    pub fn cost(&self) -> ValueVisitCost {
        self.cost
    }
    pub fn new(
        table: &TypeTable,
        ty: TypeKey,
        fields: BTreeMap<FieldId, Value>,
    ) -> Result<Arc<Self>, String> {
        match table.get(&ty) {
            Some(CompiledTypeDeclaration::Struct { fields: declared })
                if fields.len() == declared.len()
                    && fields.keys().eq(declared.keys())
                    && fields.len() <= 256 => {}
            _ => return Err("struct fields must match declaration exactly".into()),
        }
        preflight_children(fields.values())?;
        let mut value = Arc::new(Self {
            ty,
            fields,
            cost: Default::default(),
        });
        let root = Value::Struct(value.clone());
        let cost = validate_typed_value(table, ValueType::Typed(ty), &root, Default::default())?;
        drop(root);
        Arc::get_mut(&mut value).unwrap().cost = cost;
        Ok(value)
    }
    pub fn with_field(
        &self,
        table: &TypeTable,
        field: FieldId,
        value: Value,
    ) -> Result<Arc<Self>, String> {
        if !self.fields.contains_key(&field) {
            return Err("struct field is undeclared".into());
        }
        let mut fields = self.fields.clone();
        fields.insert(field, value);
        Self::new(table, self.ty, fields)
    }
}
impl TypedEnumValue {
    pub fn ty(&self) -> TypeKey {
        self.ty
    }
    pub fn variant(&self) -> VariantId {
        self.variant
    }
    pub fn cost(&self) -> ValueVisitCost {
        self.cost
    }
    pub fn new(table: &TypeTable, ty: TypeKey, variant: VariantId) -> Result<Arc<Self>, String> {
        let mut value = Arc::new(Self {
            ty,
            variant,
            cost: Default::default(),
        });
        let root = Value::Enum(value.clone());
        let cost = validate_typed_value(table, ValueType::Typed(ty), &root, Default::default())?;
        drop(root);
        Arc::get_mut(&mut value).unwrap().cost = cost;
        Ok(value)
    }
}
fn children(decl: &CompiledTypeDeclaration) -> Vec<ValueType> {
    match decl {
        CompiledTypeDeclaration::Array { element, .. } => vec![*element],
        CompiledTypeDeclaration::Struct { fields } => {
            fields.values().map(|field| field.data_type).collect()
        }
        _ => vec![],
    }
}
pub fn validate_type_table(table: &TypeTable) -> Result<(), String> {
    if table.len() > 64 {
        return Err("type table declaration budget exceeded".into());
    }
    for decl in table.values() {
        match decl {
            CompiledTypeDeclaration::Array { max_items, .. } if *max_items > 4096 => {
                return Err("array declared bound exceeds 4096".into());
            }
            CompiledTypeDeclaration::Struct { fields }
                if fields.len() > 256
                    || fields
                        .values()
                        .any(|field| field.name.trim().is_empty() || field.name.len() > 1024) =>
            {
                return Err("struct declaration budget/name is invalid".into());
            }
            CompiledTypeDeclaration::Enum { variants }
                if variants.is_empty()
                    || variants.len() > 256
                    || variants
                        .values()
                        .any(|name| name.trim().is_empty() || name.len() > 1024) =>
            {
                return Err("enum declaration budget/name is invalid".into());
            }
            _ => {}
        }
    }
    let mut depths = BTreeMap::<TypeKey, usize>::new();
    let mut active = BTreeSet::new();
    for key in table.keys() {
        let mut stack = vec![(*key, false)];
        while let Some((key, exit)) = stack.pop() {
            if depths.contains_key(&key) {
                continue;
            }
            let decl = table.get(&key).ok_or("referenced type is undeclared")?;
            if exit {
                active.remove(&key);
                let depth = children(decl)
                    .into_iter()
                    .filter_map(|ty| match ty {
                        ValueType::Typed(key) => Some(depths[&key] + 1),
                        _ => None,
                    })
                    .max()
                    .unwrap_or(1);
                if depth > 32 {
                    return Err("type declaration depth exceeded".into());
                }
                depths.insert(key, depth);
                continue;
            }
            if !active.insert(key) {
                return Err("recursive type declaration".into());
            }
            stack.push((key, true));
            for child in children(decl) {
                match child {
                    ValueType::Typed(child) => stack.push((child, false)),
                    ValueType::Any | ValueType::Object | ValueType::None => {
                        return Err("dynamic/empty compound field type is forbidden".into());
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

fn preflight_children<'a>(children: impl Iterator<Item = &'a Value>) -> Result<(), String> {
    let mut bytes = std::mem::size_of::<Value>() + std::mem::size_of::<TypeKey>();
    let mut nodes = 1usize;
    let mut logical_bytes = 0usize;
    for value in children {
        let cost = match value {
            Value::Array(value) => value.cost(),
            Value::Struct(value) => value.cost(),
            Value::Enum(value) => value.cost(),
            _ => ValueVisitCost {
                bytes: own_bytes(value),
                logical_bytes: bytes_logical_length(value),
                nodes: 1,
                depth: 1,
            },
        };
        logical_bytes = logical_bytes
            .checked_add(cost.logical_bytes)
            .filter(|n| *n <= 16 * 1024 * 1024)
            .ok_or("composite Bytes logical budget exceeded")?;
        bytes = bytes
            .checked_add(cost.bytes)
            .ok_or("composite bytes overflow")?;
        nodes = nodes
            .checked_add(cost.nodes)
            .ok_or("composite nodes overflow")?;
        if bytes > ValueVisitLimits::default().bytes
            || nodes > ValueVisitLimits::default().nodes
            || cost.depth >= ValueVisitLimits::default().depth
        {
            return Err("composite construction budget exceeded".into());
        }
    }
    Ok(())
}
fn bytes_logical_length(value: &Value) -> usize {
    match value {
        Value::Bytes(bytes) => bytes.len(),
        _ => 0,
    }
}
fn own_bytes(value: &Value) -> usize {
    std::mem::size_of::<Value>().saturating_add(match value {
        Value::Str(text) | Value::Text(text) | Value::Name(text) | Value::Object(text) => {
            text.len()
        }
        Value::Array(_) => std::mem::size_of::<TypeKey>(),
        Value::Struct(value) => std::mem::size_of::<TypeKey>().saturating_add(
            value
                .fields
                .len()
                .saturating_mul(std::mem::size_of::<FieldId>() + 32),
        ),
        Value::Enum(_) => std::mem::size_of::<TypeKey>() + std::mem::size_of::<VariantId>(),
        _ => 0,
    })
}
pub fn visit_value(
    value: &Value,
    limits: ValueVisitLimits,
    mut visitor: impl FnMut(&Value) -> Result<(), String>,
) -> Result<ValueVisitCost, String> {
    let mut cost = ValueVisitCost::default();
    let mut stack = vec![(value, 1usize)];
    while let Some((value, depth)) = stack.pop() {
        cost.nodes = cost
            .nodes
            .checked_add(1)
            .ok_or("value node budget overflow")?;
        cost.bytes = cost
            .bytes
            .checked_add(own_bytes(value))
            .ok_or("value byte budget overflow")?;
        cost.logical_bytes = cost
            .logical_bytes
            .checked_add(bytes_logical_length(value))
            .ok_or("Bytes logical length overflow")?;
        cost.depth = cost.depth.max(depth);
        if cost.nodes > limits.nodes
            || cost.bytes > limits.bytes
            || depth > limits.depth
            || cost.logical_bytes > 16 * 1024 * 1024
        {
            return Err("composite value visit budget exceeded".into());
        }
        visitor(value)?;
        match value {
            Value::Array(value) => {
                stack.extend(value.items.iter().rev().map(|value| (value, depth + 1)))
            }
            Value::Struct(value) => {
                stack.extend(value.fields.values().rev().map(|value| (value, depth + 1)))
            }
            _ => {}
        }
    }
    Ok(cost)
}
pub fn validate_typed_value(
    table: &TypeTable,
    expected: ValueType,
    value: &Value,
    limits: ValueVisitLimits,
) -> Result<ValueVisitCost, String> {
    validate_type_table(table)?;
    let cost = visit_value(value, limits, |value| match value {
        Value::Float(value) if !value.is_finite() => Err("non-finite typed number".into()),
        Value::Vector(value) if value.iter().any(|v| !v.is_finite()) => {
            Err("non-finite typed vector".into())
        }
        Value::Color(value) if value.iter().any(|v| !v.is_finite()) => {
            Err("non-finite typed color".into())
        }
        _ => Ok(()),
    })?;
    let mut stack = vec![(expected, value)];
    while let Some((expected, value)) = stack.pop() {
        if value == &Value::None && matches!(expected, ValueType::Handle | ValueType::Resource) {
            continue;
        }
        if value.value_type() != expected {
            return Err("typed value has different exact source/type".into());
        }
        if let ValueType::Typed(key) = expected {
            match (
                table
                    .get(&key)
                    .ok_or("typed value source declaration missing")?,
                value,
            ) {
                (CompiledTypeDeclaration::Array { element, max_items }, Value::Array(array)) => {
                    if array.items.len() > *max_items as usize {
                        return Err("array element bound exceeded".into());
                    }
                    stack.extend(array.items.iter().map(|value| (*element, value)));
                }
                (CompiledTypeDeclaration::Struct { fields }, Value::Struct(value)) => {
                    if fields.len() != value.fields.len() || fields.keys().ne(value.fields.keys()) {
                        return Err("struct fields must match declaration exactly".into());
                    }
                    for (id, field) in fields {
                        stack.push((field.data_type, &value.fields[id]));
                    }
                }
                (CompiledTypeDeclaration::Enum { variants }, Value::Enum(value))
                    if variants.contains_key(&value.variant) => {}
                _ => return Err("typed value shape/variant differs from declaration".into()),
            }
        }
    }
    Ok(cost)
}

pub fn validate_collection_node(
    table: &TypeTable,
    entries: &BTreeMap<crate::EntryKey, crate::CompiledEntry>,
    node: &crate::Node,
) -> Result<(), String> {
    use crate::NodeKind as N;
    let key = match &node.kind {
        N::ArrayMake { ty, .. }
        | N::ArrayGet { ty, .. }
        | N::ArraySet { ty, .. }
        | N::StructMake { ty, .. }
        | N::StructGet { ty, .. }
        | N::StructSet { ty, .. }
        | N::EnumConst { ty, .. }
        | N::EnumIs { ty, .. }
        | N::ForEach { ty, .. } => *ty,
        _ => return Ok(()),
    };
    let decl = table
        .get(&key)
        .ok_or("collection node type is undeclared")?;
    let valid = match (&node.kind, decl) {
        (
            N::ArrayMake { element, count, .. },
            CompiledTypeDeclaration::Array {
                element: decl,
                max_items,
            },
        ) => element == decl && *count <= 256 && count <= max_items,
        (
            N::ArrayGet { element, .. } | N::ArraySet { element, .. },
            CompiledTypeDeclaration::Array { element: decl, .. },
        ) => element == decl,
        (N::StructMake { fields, .. }, CompiledTypeDeclaration::Struct { fields: decl }) => {
            fields.len() == decl.len()
                && fields
                    .iter()
                    .all(|(id, ty)| decl.get(id).is_some_and(|field| field.data_type == *ty))
        }
        (
            N::StructGet {
                field, field_type, ..
            }
            | N::StructSet {
                field, field_type, ..
            },
            CompiledTypeDeclaration::Struct { fields },
        ) => fields
            .get(field)
            .is_some_and(|field| field.data_type == *field_type),
        (
            N::EnumConst { variant, .. } | N::EnumIs { variant, .. },
            CompiledTypeDeclaration::Enum { variants },
        ) => variants.contains_key(variant),
        (N::ForEach { body, .. }, CompiledTypeDeclaration::Array { element, .. }) => {
            entries.get(body).is_some_and(|entry| {
                entry.outputs.is_empty()
                    && entry.inputs.len() == 2
                    && entry
                        .inputs
                        .iter()
                        .any(|port| port.name == "item" && port.ty == *element)
                    && entry
                        .inputs
                        .iter()
                        .any(|port| port.name == "index" && port.ty == ValueType::Int)
            })
        }
        _ => false,
    };
    if !valid {
        return Err("collection node contract differs from named declaration/body".into());
    }
    let expected = crate::Node::new("expected", node.kind.clone());
    if node.input_types != expected.input_types
        || node.output_types != expected.output_types
        || node.outputs != expected.outputs
    {
        return Err("collection dynamic pins differ from declared contract".into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "controlled_value_tests.rs"]
mod tests;
