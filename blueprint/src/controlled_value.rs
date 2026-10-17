//! Frozen definition-qualified types and immutable, checked composite values.
mod canonicalization;
use crate::{FrozenResourceRef, Value, ValueType};
use blueprint_definition::{DefinitionId, FieldId, TypeId, VariantId};
pub use canonicalization::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct DefinitionSourceKey {
    pub resource: FrozenResourceRef,
    pub definition: DefinitionId,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct TypeKey {
    pub source: crate::TypeSource,
    pub id: TypeId,
}
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledStructField {
    pub name: String,
    pub data_type: ValueType,
    pub numeric: Option<blueprint_definition::NumericContract>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum CompiledTypeDeclaration {
    Array {
        element: ValueType,
        max_items: u32,
        element_numeric: Option<blueprint_definition::NumericContract>,
    },
    Struct {
        fields: BTreeMap<FieldId, CompiledStructField>,
    },
    Enum {
        variants: BTreeMap<VariantId, String>,
    },
}
pub type TypeTable = BTreeMap<TypeKey, CompiledTypeDeclaration>;
/// Only the actual nominal closure activates numeric processing; unrelated
/// declarations must not reduce otherwise legal variable/root capacity.
pub fn type_requires_numeric(table: &TypeTable, root: &TypeKey) -> bool {
    fn walk<'a>(
        table: &'a TypeTable,
        key: &TypeKey,
        seen: &mut [Option<&'a TypeKey>; 64],
        count: &mut usize,
    ) -> bool {
        let Some((key, declaration)) = table.get_key_value(key) else {
            return false;
        };
        if seen[..*count].iter().flatten().any(|prior| *prior == key) {
            return false;
        }
        if *count == seen.len() {
            return false;
        }
        seen[*count] = Some(key);
        *count += 1;
        match declaration {
            CompiledTypeDeclaration::Array {element,element_numeric,..} => element_numeric.is_some() || matches!(element,ValueType::Typed(child) if walk(table,child,seen,count)),
            CompiledTypeDeclaration::Struct {fields} => fields.values().any(|field| field.numeric.is_some() || matches!(&field.data_type,ValueType::Typed(child) if walk(table,child,seen,count))),
            _=>false,
        }
    }
    walk(table, root, &mut [None; 64], &mut 0)
}
pub fn values_require_numeric<'a>(
    table: &TypeTable,
    values: impl IntoIterator<Item = &'a Value>,
) -> bool {
    values.into_iter().any(|value| match value {
        Value::Array(value) => type_requires_numeric(table, value.ty()),
        Value::Struct(value) => type_requires_numeric(table, value.ty()),
        Value::Enum(value) => type_requires_numeric(table, value.ty()),
        _ => false,
    })
}
fn numeric_number(
    numeric: Option<&blueprint_definition::NumericContract>,
    value: &Value,
) -> Result<Option<f64>, String> {
    let Some(numeric) = numeric else {
        return Ok(None);
    };
    use blueprint_definition::function_library::ScalarValue as S;
    let scalar = match value {
        Value::Int(value) => S::Integer(*value),
        Value::Float(value) => S::Number(*value),
        _ => return Err("numeric member has a different value type".into()),
    };
    match numeric
        .normalize(&scalar)
        .map_err(|error| error.to_string())?
    {
        S::Number(value) => Ok(Some(value)),
        S::Integer(_) => Ok(None),
        _ => unreachable!("numeric contract rejects non-numeric types"),
    }
}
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
#[cfg(test)]
std::thread_local! { static COMPOSITE_COPY_ATTEMPTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
#[cfg(test)]
pub(crate) fn reset_composite_copy_attempts() {
    COMPOSITE_COPY_ATTEMPTS.with(|n| n.set(0));
}
#[cfg(test)]
pub(crate) fn composite_copy_attempts() -> usize {
    COMPOSITE_COPY_ATTEMPTS.with(std::cell::Cell::get)
}
#[cfg(test)]
pub(crate) fn record_composite_copy_attempt() {
    COMPOSITE_COPY_ATTEMPTS.with(|n| n.set(n.get() + 1));
}
impl TypedArrayValue {
    pub fn ty(&self) -> &TypeKey {
        &self.ty
    }
    pub fn items(&self) -> &[Value] {
        &self.items
    }
    pub fn cost(&self) -> ValueVisitCost {
        self.cost
    }
    /// Borrowed validation and copy-cost preflight before any item clone/allocation.
    /// ```compile_fail
    /// use blueprint::{TypedArrayValue, TypeTable, TypeKey, Value};
    /// fn unstable(table: &TypeTable, key: &TypeKey, value: &Value) {
    ///     TypedArrayValue::preflight(table, key, std::iter::once(value));
    /// }
    /// ```
    pub fn preflight(
        table: &TypeTable,
        ty: &TypeKey,
        items: &[&Value],
    ) -> Result<ValueVisitCost, String> {
        Self::preflight_iter(table, ty, items.iter().copied())
    }
    fn preflight_iter<'a>(
        table: &TypeTable,
        ty: &TypeKey,
        items: impl ExactSizeIterator<Item = &'a Value> + Clone,
    ) -> Result<ValueVisitCost, String> {
        validate_type_table(table)?;
        let Some(CompiledTypeDeclaration::Array {
            element,
            max_items,
            element_numeric,
        }) = table.get(ty)
        else {
            return Err("array type/bound is invalid".into());
        };
        if items.len() > *max_items as usize || items.len() > 4096 {
            return Err("array type/bound is invalid".into());
        }
        let cost = preflight_children(
            items.clone(),
            std::mem::size_of::<Value>() + std::mem::size_of::<TypeKey>(),
        )?;
        for item in items {
            numeric_number(element_numeric.as_ref(), item)?;
            validate_typed_value_checked(table, element, item, Default::default())?;
        }
        Ok(cost)
    }
    pub fn new(table: &TypeTable, ty: TypeKey, items: Vec<Value>) -> Result<Arc<Self>, String> {
        let cost = Self::preflight_iter(table, &ty, items.iter())?;
        let ty = table.get_key_value(&ty).expect("validated key").0.clone();
        canonical_constructor_array(
            table,
            Arc::new(Self {
                ty,
                items: items.into(),
                cost,
            }),
        )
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
        let projected = self
            .items
            .iter()
            .enumerate()
            .map(|(i, existing)| if i == index { &value } else { existing });
        let cost = Self::preflight_iter(table, &self.ty, projected)?;
        #[cfg(test)]
        record_composite_copy_attempt();
        let mut items = Vec::new();
        items
            .try_reserve_exact(self.items.len())
            .map_err(|_| "array copy allocation failed")?;
        let mut replacement = Some(value);
        for (i, existing) in self.items.iter().enumerate() {
            items.push(if i == index {
                replacement.take().expect("checked replacement index")
            } else {
                existing.clone()
            });
        }
        canonical_constructor_array(
            table,
            Arc::new(Self {
                ty: table
                    .get_key_value(&self.ty)
                    .expect("validated key")
                    .0
                    .clone(),
                items: items.into(),
                cost,
            }),
        )
    }
}
impl TypedStructValue {
    pub fn ty(&self) -> &TypeKey {
        &self.ty
    }
    pub fn fields(&self) -> &BTreeMap<FieldId, Value> {
        &self.fields
    }
    pub fn cost(&self) -> ValueVisitCost {
        self.cost
    }
    /// Stable field/reference snapshot; no user iterator can change between passes.
    /// ```compile_fail
    /// use blueprint::{TypedStructValue, TypeTable, TypeKey, Value};
    /// use blueprint_definition::FieldId;
    /// fn unstable(table: &TypeTable, key: &TypeKey, field: FieldId, value: &Value) {
    ///     TypedStructValue::preflight(table, key, std::iter::once((field, value)));
    /// }
    /// ```
    pub fn preflight(
        table: &TypeTable,
        ty: &TypeKey,
        fields: &[(FieldId, &Value)],
    ) -> Result<ValueVisitCost, String> {
        Self::preflight_iter(table, ty, fields.iter().copied())
    }
    fn preflight_iter<'a>(
        table: &TypeTable,
        ty: &TypeKey,
        fields: impl ExactSizeIterator<Item = (FieldId, &'a Value)> + Clone,
    ) -> Result<ValueVisitCost, String> {
        validate_type_table(table)?;
        let Some(CompiledTypeDeclaration::Struct { fields: declared }) = table.get(ty) else {
            return Err("struct fields must match declaration exactly".into());
        };
        if fields.len() != declared.len() || fields.len() > 256 {
            return Err("struct fields must match declaration exactly".into());
        }
        let cost = preflight_children(
            fields.clone().map(|(_, value)| value),
            std::mem::size_of::<Value>()
                + std::mem::size_of::<TypeKey>()
                + fields.len() * (std::mem::size_of::<FieldId>() + 32),
        )?;
        for ((id, value), (expected_id, field)) in fields.zip(declared) {
            if id != *expected_id {
                return Err("struct fields must match declaration exactly".into());
            }
            numeric_number(field.numeric.as_ref(), value)?;
            validate_typed_value_checked(table, &field.data_type, value, Default::default())?;
        }
        Ok(cost)
    }
    pub fn new(
        table: &TypeTable,
        ty: TypeKey,
        fields: BTreeMap<FieldId, Value>,
    ) -> Result<Arc<Self>, String> {
        let cost = Self::preflight_iter(table, &ty, fields.iter().map(|(id, value)| (*id, value)))?;
        let ty = table.get_key_value(&ty).expect("validated key").0.clone();
        canonical_constructor_struct(table, Arc::new(Self { ty, fields, cost }))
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
        let projected = self
            .fields
            .iter()
            .map(|(id, existing)| (*id, if *id == field { &value } else { existing }));
        let cost = Self::preflight_iter(table, &self.ty, projected)?;
        #[cfg(test)]
        record_composite_copy_attempt();
        let mut replacement = Some(value);
        let fields = self
            .fields
            .iter()
            .map(|(id, existing)| {
                (
                    *id,
                    if *id == field {
                        replacement.take().expect("checked replacement field")
                    } else {
                        existing.clone()
                    },
                )
            })
            .collect();
        canonical_constructor_struct(
            table,
            Arc::new(Self {
                ty: table
                    .get_key_value(&self.ty)
                    .expect("validated key")
                    .0
                    .clone(),
                fields,
                cost,
            }),
        )
    }
}
impl TypedEnumValue {
    pub fn ty(&self) -> &TypeKey {
        &self.ty
    }
    pub fn variant(&self) -> VariantId {
        self.variant
    }
    pub fn cost(&self) -> ValueVisitCost {
        self.cost
    }
    pub fn new(table: &TypeTable, ty: TypeKey, variant: VariantId) -> Result<Arc<Self>, String> {
        validate_type_table(table)?;
        if !matches!(table.get(&ty), Some(CompiledTypeDeclaration::Enum { variants }) if variants.contains_key(&variant))
        {
            return Err("typed value shape/variant differs from declaration".into());
        }
        let cost = ValueVisitCost {
            bytes: std::mem::size_of::<Value>()
                + std::mem::size_of::<TypeKey>()
                + std::mem::size_of::<VariantId>(),
            nodes: 1,
            depth: 1,
            logical_bytes: 0,
        };
        Ok(Arc::new(Self { ty, variant, cost }))
    }
}
fn children(decl: &CompiledTypeDeclaration) -> Vec<ValueType> {
    match decl {
        CompiledTypeDeclaration::Array { element, .. } => vec![element.clone()],
        CompiledTypeDeclaration::Struct { fields } => fields
            .values()
            .map(|field| field.data_type.clone())
            .collect(),
        _ => vec![],
    }
}
pub fn validate_type_table(table: &TypeTable) -> Result<(), String> {
    if table.len() > 64 {
        return Err("type table declaration budget exceeded".into());
    }
    crate::type_table_source_bytes(table)?;
    for (key, decl) in table {
        let validate_numeric = |ty: &ValueType,
                                numeric: Option<&blueprint_definition::NumericContract>|
         -> Result<(), String> {
            if let Some(numeric) = numeric {
                let pin = match ty {
                    ValueType::Int => blueprint_definition::PinType::Integer,
                    ValueType::Float => blueprint_definition::PinType::Number,
                    _ => return Err("numeric contract requires an integer or number leaf".into()),
                };
                numeric
                    .validate_for(pin)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        };
        match decl {
            CompiledTypeDeclaration::Array {
                element,
                element_numeric,
                ..
            } => validate_numeric(element, element_numeric.as_ref())?,
            CompiledTypeDeclaration::Struct { fields } => {
                for field in fields.values() {
                    validate_numeric(&field.data_type, field.numeric.as_ref())?;
                }
            }
            _ => {}
        }
        if matches!(key.source, crate::TypeSource::Library(_)) {
            if matches!(decl, CompiledTypeDeclaration::Array { max_items: 0, .. }) {
                return Err("library array bound must be positive".into());
            }
            for child in children(decl) {
                match child {
                    ValueType::Typed(child) if child.source == key.source => {}
                    ValueType::Typed(_)
                    | ValueType::Bytes
                    | ValueType::Handle
                    | ValueType::Resource
                    | ValueType::Object
                    | ValueType::Any
                    | ValueType::None => return Err(
                        "library type closure contains a foreign source or runtime/dynamic leaf"
                            .into(),
                    ),
                    _ => {}
                }
            }
        }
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
        let mut stack = vec![(key.clone(), false)];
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
            if !active.insert(key.clone()) {
                return Err("recursive type declaration".into());
            }
            stack.push((key.clone(), true));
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

fn preflight_children<'a>(
    children: impl Iterator<Item = &'a Value>,
    root_bytes: usize,
) -> Result<ValueVisitCost, String> {
    let mut cost = ValueVisitCost {
        bytes: root_bytes,
        nodes: 1,
        depth: 1,
        logical_bytes: 0,
    };
    for value in children {
        let child = match value {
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
        cost.logical_bytes = cost
            .logical_bytes
            .checked_add(child.logical_bytes)
            .filter(|n| *n <= 16 * 1024 * 1024)
            .ok_or("composite Bytes logical budget exceeded")?;
        cost.bytes = cost
            .bytes
            .checked_add(child.bytes)
            .ok_or("composite bytes overflow")?;
        cost.nodes = cost
            .nodes
            .checked_add(child.nodes)
            .ok_or("composite nodes overflow")?;
        cost.depth = cost.depth.max(
            child
                .depth
                .checked_add(1)
                .ok_or("composite depth overflow")?,
        );
        let limits = ValueVisitLimits::default();
        if cost.bytes > limits.bytes || cost.nodes > limits.nodes || cost.depth > limits.depth {
            return Err("composite construction budget exceeded".into());
        }
    }
    Ok(cost)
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
/// Bounded borrowed traversal without a heap-backed reference stack. The visitor
/// sees the same deterministic preorder; it does not clone/normalize values.
pub fn visit_value(
    value: &Value,
    limits: ValueVisitLimits,
    mut visitor: impl FnMut(&Value) -> Result<(), String>,
) -> Result<ValueVisitCost, String> {
    fn walk(
        value: &Value,
        depth: usize,
        limits: ValueVisitLimits,
        cost: &mut ValueVisitCost,
        visitor: &mut impl FnMut(&Value) -> Result<(), String>,
    ) -> Result<(), String> {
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
        if depth > limits.depth.min(32)
            || cost.nodes > limits.nodes
            || cost.bytes > limits.bytes
            || cost.logical_bytes > 16 * 1024 * 1024
        {
            return Err("composite value visit budget exceeded".into());
        }
        visitor(value)?;
        match value {
            Value::Array(body) => {
                for child in body.items.iter() {
                    walk(child, depth + 1, limits, cost, visitor)?
                }
            }
            Value::Struct(body) => {
                for child in body.fields.values() {
                    walk(child, depth + 1, limits, cost, visitor)?
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut cost = ValueVisitCost::default();
    walk(value, 1, limits, &mut cost, &mut visitor)?;
    Ok(cost)
}
pub fn validate_typed_value(
    table: &TypeTable,
    expected: &ValueType,
    value: &Value,
    limits: ValueVisitLimits,
) -> Result<ValueVisitCost, String> {
    validate_type_table(table)?;
    validate_typed_value_checked(table, expected, value, limits)
}
fn validate_typed_value_checked(
    table: &TypeTable,
    expected: &ValueType,
    value: &Value,
    limits: ValueVisitLimits,
) -> Result<ValueVisitCost, String> {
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
    let mut stack = vec![(
        expected,
        value,
        None::<&blueprint_definition::NumericContract>,
    )];
    while let Some((expected, value, numeric)) = stack.pop() {
        numeric_number(numeric, value)?;
        if value == &Value::None && matches!(expected, ValueType::Handle | ValueType::Resource) {
            continue;
        }
        if &value.value_type() != expected {
            return Err("typed value has different exact source/type".into());
        }
        if let ValueType::Typed(key) = expected {
            match (
                table
                    .get(key)
                    .ok_or("typed value source declaration missing")?,
                value,
            ) {
                (
                    CompiledTypeDeclaration::Array {
                        element,
                        max_items,
                        element_numeric,
                    },
                    Value::Array(array),
                ) => {
                    if array.items.len() > *max_items as usize {
                        return Err("array element bound exceeded".into());
                    }
                    stack.extend(
                        array
                            .items
                            .iter()
                            .map(|value| (element, value, element_numeric.as_ref())),
                    );
                }
                (CompiledTypeDeclaration::Struct { fields }, Value::Struct(value)) => {
                    if fields.len() != value.fields.len() || fields.keys().ne(value.fields.keys()) {
                        return Err("struct fields must match declaration exactly".into());
                    }
                    for (id, field) in fields {
                        stack.push((&field.data_type, &value.fields[id], field.numeric.as_ref()));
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
        | N::ForEach { ty, .. } => ty,
        _ => return Ok(()),
    };
    let decl = table.get(key).ok_or("collection node type is undeclared")?;
    let valid = match (&node.kind, decl) {
        (
            N::ArrayMake { element, count, .. },
            CompiledTypeDeclaration::Array {
                element: decl,
                max_items,
                ..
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
                    .all(|(id, ty)| decl.get(id).is_some_and(|field| &field.data_type == ty))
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
                        .any(|port| port.name == "item" && &port.ty == element)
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

fn canonical_constructor_array(
    table: &TypeTable,
    value: Arc<TypedArrayValue>,
) -> Result<Arc<TypedArrayValue>, String> {
    let expected = ValueType::Typed(value.ty.clone());
    let batch = prepare_canonical_owned(
        table,
        &[expected],
        vec![Value::Array(value)],
        Default::default(),
    )
    .map_err(|e| e.message)?;
    let Value::Array(value) = batch
        .materialize()
        .map_err(|e| e.message)?
        .pop()
        .expect("one array")
    else {
        unreachable!()
    };
    Ok(value)
}
fn canonical_constructor_struct(
    table: &TypeTable,
    value: Arc<TypedStructValue>,
) -> Result<Arc<TypedStructValue>, String> {
    let expected = ValueType::Typed(value.ty.clone());
    let batch = prepare_canonical_owned(
        table,
        &[expected],
        vec![Value::Struct(value)],
        Default::default(),
    )
    .map_err(|e| e.message)?;
    let Value::Struct(value) = batch
        .materialize()
        .map_err(|e| e.message)?
        .pop()
        .expect("one record")
    else {
        unreachable!()
    };
    Ok(value)
}

#[cfg(test)]
#[path = "controlled_value/canonicalization_tests.rs"]
mod canonicalization_tests;
