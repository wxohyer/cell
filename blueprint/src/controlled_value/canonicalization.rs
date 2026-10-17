//! Receiver-table canonicalization. This is a bounded value transform, not a
//! Library authorization or a Runtime storage reservation. Callers reserve the
//! reported costs before materializing or publishing the sealed candidate.
use super::*;
#[derive(Clone, Copy, Debug)]
pub struct CanonicalLimits {
    pub value: ValueVisitLimits,
    pub aggregate_bytes: usize,
    pub copy_bytes: usize,
    pub temporary_bytes: usize,
}
impl Default for CanonicalLimits {
    fn default() -> Self {
        Self {
            value: Default::default(),
            aggregate_bytes: 16 * 1024 * 1024,
            copy_bytes: 16 * 1024 * 1024,
            temporary_bytes: 16 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CanonicalCost {
    pub retained_bytes: usize,
    pub copy_bytes: usize,
    pub temporary_bytes: usize,
    pub visited_nodes: usize,
    pub rebuild_nodes: usize,
}
pub struct CanonicalRejected {
    values: Vec<Value>,
    pub message: String,
}
impl std::fmt::Debug for CanonicalRejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CanonicalRejected")
            .field("count", &self.values.len())
            .field("message", &self.message)
            .finish_non_exhaustive()
    }
}
impl CanonicalRejected {
    pub fn into_values(self) -> Vec<Value> {
        self.values
    }
}
#[derive(Clone)]
enum Recipe {
    Keep,
    Number(f64),
    Enum(TypeKey),
    Array {
        key: TypeKey,
        children: Vec<Recipe>,
        header_only: bool,
        owned_items: bool,
    },
    Struct {
        key: TypeKey,
        children: Vec<(FieldId, Recipe)>,
        owned: bool,
    },
}
pub(crate) fn canonical_recipe_scratch_bytes() -> usize {
    std::mem::size_of::<Recipe>() + 192
}
impl Recipe {
    fn keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}
/// Sealed receiver-table plan. Its values and recipes cannot be changed between
/// preflight and materialization.
/// ```compile_fail
/// fn change(plan: &mut blueprint::CanonicalBatch<'_>) {
///     plan.values.clear();
/// }
/// ```
pub struct CanonicalBatch<'a> {
    table: &'a TypeTable,
    values: Vec<Value>,
    recipes: Vec<Recipe>,
    cost: CanonicalCost,
}
/// Borrowed inputs remain immutable throughout the plan lifetime.
/// ```compile_fail
/// fn change(plan: &mut blueprint::BorrowedCanonicalBatch<'_>) {
///     plan.values = &[];
/// }
/// ```
pub struct BorrowedCanonicalBatch<'a> {
    table: &'a TypeTable,
    values: &'a [&'a Value],
    recipes: Vec<Recipe>,
    cost: CanonicalCost,
}
impl CanonicalBatch<'_> {
    pub fn cost(&self) -> CanonicalCost {
        self.cost
    }
    pub fn materialize(self) -> Result<Vec<Value>, CanonicalRejected> {
        let _table = self.table;
        if self.recipes.is_empty() {
            return Ok(self.values);
        }
        let mut output = Vec::new();
        if output.try_reserve_exact(self.values.len()).is_err() {
            return Err(CanonicalRejected {
                values: self.values,
                message: "canonical output allocation failed".into(),
            });
        }
        for (value, recipe) in self.values.into_iter().zip(self.recipes) {
            output.push(apply_owned(value, &recipe));
        }
        Ok(output)
    }
}
impl BorrowedCanonicalBatch<'_> {
    pub fn cost(&self) -> CanonicalCost {
        self.cost
    }
    pub fn materialize(self) -> Result<Vec<Value>, String> {
        let _table = self.table;
        let mut output = Vec::new();
        output
            .try_reserve_exact(self.values.len())
            .map_err(|_| "canonical output allocation failed")?;
        if self.recipes.is_empty() {
            for value in self.values {
                if scalar_copy(value) > 0 {
                    record_copy();
                }
                output.push((*value).clone());
            }
            return Ok(output);
        }
        for (value, recipe) in self.values.iter().zip(&self.recipes) {
            output.push(apply_borrowed(value, recipe));
        }
        Ok(output)
    }
}
pub fn prepare_canonical_owned<'a>(
    table: &'a TypeTable,
    expected: &[ValueType],
    mut values: Vec<Value>,
    limits: CanonicalLimits,
) -> Result<CanonicalBatch<'a>, CanonicalRejected> {
    if values.len() != expected.len() || values.len() > 256 {
        return Err(CanonicalRejected {
            values,
            message: "canonical batch signature/bound differs".into(),
        });
    }
    let cost =
        match estimate_canonical_cost(table, expected.iter().zip(values.iter()), limits, false) {
            Ok(cost) => cost,
            Err(message) => return Err(CanonicalRejected { values, message }),
        };
    if cost.rebuild_nodes == 0 {
        return Ok(CanonicalBatch {
            table,
            values,
            recipes: Vec::new(),
            cost,
        });
    }
    let mut owned = BTreeSet::new();
    for value in &mut values {
        collect_owned(value, &mut owned);
    }
    let result = plan_batch(
        table,
        &values.iter().collect::<Vec<_>>(),
        &owned,
        false,
        cost,
        limits,
    );
    match result {
        Ok((recipes, cost)) => Ok(CanonicalBatch {
            table,
            values,
            recipes,
            cost,
        }),
        Err(message) => Err(CanonicalRejected { values, message }),
    }
}
pub fn prepare_canonical_borrowed<'a>(
    table: &'a TypeTable,
    expected: &[ValueType],
    values: &'a [&'a Value],
    limits: CanonicalLimits,
) -> Result<BorrowedCanonicalBatch<'a>, String> {
    if values.len() != expected.len() {
        return Err("canonical batch signature differs".into());
    }
    let cost = estimate_canonical_cost(
        table,
        expected.iter().zip(values.iter().copied()),
        limits,
        true,
    )?;
    if cost.rebuild_nodes == 0 {
        return Ok(BorrowedCanonicalBatch {
            table,
            values,
            recipes: Vec::new(),
            cost,
        });
    }
    let (recipes, cost) = plan_batch(table, values, &BTreeSet::new(), true, cost, limits)?;
    Ok(BorrowedCanonicalBatch {
        table,
        values,
        recipes,
        cost,
    })
}
fn ptr<T: ?Sized>(arc: &Arc<T>) -> usize {
    Arc::as_ptr(arc) as *const () as usize
}
fn collect_owned(value: &mut Value, owned: &mut BTreeSet<(u8, usize)>) {
    match value {
        Value::Array(arc) => {
            let id = ptr(arc);
            if let Some(body) = Arc::get_mut(arc) {
                owned.insert((0, id));
                let id = ptr(&body.items);
                if let Some(items) = Arc::get_mut(&mut body.items) {
                    owned.insert((1, id));
                    for value in items {
                        collect_owned(value, owned);
                    }
                }
            }
        }
        Value::Struct(arc) => {
            let id = ptr(arc);
            if let Some(body) = Arc::get_mut(arc) {
                owned.insert((2, id));
                for value in body.fields.values_mut() {
                    collect_owned(value, owned);
                }
            }
        }
        _ => {}
    }
}
fn same_allocation(a: &TypeKey, b: &TypeKey) -> bool {
    a == b
        && match (&a.source, &b.source) {
            (crate::TypeSource::Library(a), crate::TypeSource::Library(b)) => Arc::ptr_eq(a, b),
            _ => true,
        }
}
fn plan_batch(
    table: &TypeTable,
    values: &[&Value],
    owned: &BTreeSet<(u8, usize)>,
    borrowed: bool,
    cost: CanonicalCost,
    limits: CanonicalLimits,
) -> Result<(Vec<Recipe>, CanonicalCost), String> {
    let mut recipes = Vec::new();
    recipes
        .try_reserve_exact(values.len())
        .map_err(|_| "canonical plan allocation failed")?;
    for value in values {
        let recipe = plan(table, value, owned, None)?;
        let copy = copy_cost(value, &recipe, borrowed)?;
        if copy > cost.copy_bytes || copy > limits.copy_bytes {
            return Err("canonical plan exceeds reserved copy cost".into());
        }
        recipes.push(recipe);
    }
    Ok((recipes, cost))
}
fn plan(
    table: &TypeTable,
    value: &Value,
    owned: &BTreeSet<(u8, usize)>,
    numeric: Option<&blueprint_definition::NumericContract>,
) -> Result<Recipe, String> {
    if let Some(number) = numeric_number(numeric, value)?
        && let Value::Float(actual) = value
        && actual.to_bits() != number.to_bits()
    {
        return Ok(Recipe::Number(number));
    }
    match value {
        Value::Array(array) => {
            let key = table
                .get_key_value(&array.ty)
                .ok_or("canonical array key absent")?
                .0
                .clone();
            let CompiledTypeDeclaration::Array {
                element_numeric, ..
            } = &table[&key]
            else {
                return Err("canonical array declaration differs".into());
            };
            let children = array
                .items
                .iter()
                .map(|v| plan(table, v, owned, element_numeric.as_ref()))
                .collect::<Result<Vec<_>, _>>()?;
            let all = children.iter().all(Recipe::keep);
            if all && same_allocation(&key, &array.ty) {
                Ok(Recipe::Keep)
            } else {
                Ok(Recipe::Array {
                    key,
                    children,
                    header_only: all,
                    owned_items: owned.contains(&(1, ptr(&array.items))),
                })
            }
        }
        Value::Struct(record) => {
            let key = table
                .get_key_value(&record.ty)
                .ok_or("canonical struct key absent")?
                .0
                .clone();
            let CompiledTypeDeclaration::Struct { fields } = &table[&key] else {
                return Err("canonical struct declaration differs".into());
            };
            let children = record
                .fields
                .iter()
                .map(|(id, v)| Ok((*id, plan(table, v, owned, fields[id].numeric.as_ref())?)))
                .collect::<Result<Vec<_>, String>>()?;
            if children.iter().all(|(_, r)| r.keep()) && same_allocation(&key, &record.ty) {
                Ok(Recipe::Keep)
            } else {
                Ok(Recipe::Struct {
                    key,
                    children,
                    owned: owned.contains(&(2, ptr(record))),
                })
            }
        }
        Value::Enum(value) => {
            let key = table
                .get_key_value(&value.ty)
                .ok_or("canonical enum key absent")?
                .0
                .clone();
            if same_allocation(&key, &value.ty) {
                Ok(Recipe::Keep)
            } else {
                Ok(Recipe::Enum(key))
            }
        }
        _ => Ok(Recipe::Keep),
    }
}
fn scalar_copy(value: &Value) -> usize {
    match value {
        Value::Str(s) | Value::Text(s) | Value::Name(s) | Value::Object(s) => s.len(),
        _ => 0,
    }
}
fn copy_cost(value: &Value, recipe: &Recipe, borrowed: bool) -> Result<usize, String> {
    let add = |a: usize, b: usize| {
        a.checked_add(b)
            .ok_or("canonical copy cost overflow".to_owned())
    };
    Ok(match (value, recipe) {
        (_, Recipe::Keep) => {
            if borrowed {
                scalar_copy(value)
            } else {
                0
            }
        }
        (Value::Float(_), Recipe::Number(_)) => 0,
        (_, Recipe::Enum(_)) => std::mem::size_of::<TypedEnumValue>() + 64,
        (
            Value::Array(array),
            Recipe::Array {
                children,
                header_only,
                owned_items,
                ..
            },
        ) => {
            let mut n = std::mem::size_of::<TypedArrayValue>() + 64;
            if !header_only {
                if !owned_items {
                    n = add(n, array.items.len() * std::mem::size_of::<Value>() + 64)?;
                }
                for (v, r) in array.items.iter().zip(children) {
                    n = add(n, copy_cost(v, r, !owned_items)?)?;
                }
            }
            n
        }
        (
            Value::Struct(record),
            Recipe::Struct {
                children, owned, ..
            },
        ) => {
            let mut n = std::mem::size_of::<TypedStructValue>() + 64;
            if !owned {
                n = add(
                    n,
                    record.fields.len() * (std::mem::size_of::<(FieldId, Value)>() + 96),
                )?;
            }
            for (id, r) in children {
                n = add(n, copy_cost(&record.fields[id], r, !owned)?)?;
            }
            n
        }
        _ => return Err("canonical recipe differs from frozen value".into()),
    })
}
fn record_copy() {
    #[cfg(test)]
    super::record_composite_copy_attempt();
}
fn apply_borrowed(value: &Value, recipe: &Recipe) -> Value {
    match (value, recipe) {
        (Value::Float(_), Recipe::Number(value)) => Value::Float(*value),
        (_, Recipe::Keep) => {
            if scalar_copy(value) > 0 {
                record_copy();
            }
            value.clone()
        }
        (Value::Enum(value), Recipe::Enum(key)) => Value::Enum(Arc::new(TypedEnumValue {
            ty: key.clone(),
            variant: value.variant,
            cost: value.cost,
        })),
        (
            Value::Array(value),
            Recipe::Array {
                key,
                children,
                header_only,
                ..
            },
        ) => {
            let items = if *header_only {
                value.items.clone()
            } else {
                record_copy();
                value
                    .items
                    .iter()
                    .zip(children)
                    .map(|(v, r)| apply_borrowed(v, r))
                    .collect::<Vec<_>>()
                    .into()
            };
            Value::Array(Arc::new(TypedArrayValue {
                ty: key.clone(),
                items,
                cost: value.cost,
            }))
        }
        (Value::Struct(value), Recipe::Struct { key, children, .. }) => {
            record_copy();
            let fields = children
                .iter()
                .map(|(id, r)| (*id, apply_borrowed(&value.fields[id], r)))
                .collect();
            Value::Struct(Arc::new(TypedStructValue {
                ty: key.clone(),
                fields,
                cost: value.cost,
            }))
        }
        _ => unreachable!("sealed canonical recipe"),
    }
}
fn apply_owned(value: Value, recipe: &Recipe) -> Value {
    match (value, recipe) {
        (Value::Float(_), Recipe::Number(value)) => Value::Float(*value),
        (value, Recipe::Keep) => value,
        (
            Value::Struct(arc),
            Recipe::Struct {
                key,
                children,
                owned: true,
            },
        ) => match Arc::try_unwrap(arc) {
            Ok(mut body) => {
                body.ty = key.clone();
                for (id, r) in children {
                    let slot = body.fields.get_mut(id).expect("sealed field");
                    let value = std::mem::replace(slot, Value::None);
                    *slot = apply_owned(value, r);
                }
                Value::Struct(Arc::new(body))
            }
            Err(arc) => apply_borrowed(&Value::Struct(arc), recipe),
        },
        (
            Value::Array(mut arc),
            Recipe::Array {
                key,
                children,
                header_only,
                owned_items: true,
            },
        ) => {
            let body = Arc::get_mut(&mut arc).expect("sealed unique array body");
            body.ty = key.clone();
            if !header_only {
                let items = Arc::get_mut(&mut body.items).expect("sealed unique array items");
                for (v, r) in items.iter_mut().zip(children) {
                    let old = std::mem::replace(v, Value::None);
                    *v = apply_owned(old, r);
                }
            }
            Value::Array(arc)
        }
        (value, recipe) => apply_borrowed(&value, recipe),
    }
}

/// Single pass, bounded, allocation-free dry scan. Iterator length and Clone are
/// never trusted: actual roots and recursively visited nodes are counted. A
/// caller must reserve this cost before prepare; prepare repeats the scan against
/// its sealed actual inputs and rejects changed/under-reserved inputs.
pub fn estimate_canonical_cost<'a>(
    table: &TypeTable,
    inputs: impl IntoIterator<Item = (&'a ValueType, &'a Value)>,
    limits: CanonicalLimits,
    borrowed: bool,
) -> Result<CanonicalCost, String> {
    if table.len() > 64 {
        return Err("canonical type table budget exceeded".into());
    }
    let mut cost = CanonicalCost::default();
    let mut roots = 0usize;
    let mut logical_bytes = 0usize;
    for (expected, value) in inputs {
        roots += 1;
        if roots > 256 {
            return Err("canonical root budget exceeded".into());
        }
        let mut nodes = 0usize;
        let scan = dry_value(
            table,
            expected,
            value,
            1,
            &mut nodes,
            &mut logical_bytes,
            limits.value,
            None,
        )?;
        cost.visited_nodes = cost
            .visited_nodes
            .checked_add(nodes)
            .filter(|n| *n <= 16384)
            .ok_or("canonical batch node budget exceeded")?;
        cost.retained_bytes = cost
            .retained_bytes
            .checked_add(scan.retained)
            .filter(|n| *n <= limits.aggregate_bytes.min(16 * 1024 * 1024))
            .ok_or("canonical aggregate budget exceeded")?;
        cost.copy_bytes = cost
            .copy_bytes
            .checked_add(if scan.canonical {
                if borrowed { scalar_copy(value) } else { 0 }
            } else {
                scan.copy
            })
            .filter(|n| *n <= limits.copy_bytes.min(16 * 1024 * 1024))
            .ok_or("canonical copy budget exceeded")?;
        cost.rebuild_nodes = cost
            .rebuild_nodes
            .checked_add(scan.rebuilds)
            .ok_or("canonical rebuild overflow")?;
    }
    if cost.rebuild_nodes > 0 {
        cost.temporary_bytes = cost
            .visited_nodes
            .checked_mul(std::mem::size_of::<Recipe>() + 192)
            .and_then(|n| n.checked_add(roots * (std::mem::size_of::<Value>() + 128)))
            .ok_or("canonical temporary overflow")?;
    } else if borrowed {
        cost.temporary_bytes = roots
            .checked_mul(std::mem::size_of::<Value>() + 128)
            .ok_or("canonical temporary overflow")?;
    }
    if cost.temporary_bytes > limits.temporary_bytes.min(16 * 1024 * 1024) {
        return Err("canonical temporary budget exceeded".into());
    }
    Ok(cost)
}
struct Dry {
    canonical: bool,
    retained: usize,
    copy: usize,
    rebuilds: usize,
}
fn dry_value(
    table: &TypeTable,
    expected: &ValueType,
    value: &Value,
    depth: usize,
    nodes: &mut usize,
    logical_bytes: &mut usize,
    limits: ValueVisitLimits,
    numeric: Option<&blueprint_definition::NumericContract>,
) -> Result<Dry, String> {
    *nodes = nodes
        .checked_add(1)
        .filter(|n| *n <= limits.nodes.min(16384))
        .ok_or("canonical node budget exceeded")?;
    if depth > limits.depth.min(32) {
        return Err("canonical depth budget exceeded".into());
    }
    if depth > 1 {
        if expected != &value.value_type()
            && !(matches!(value, Value::None)
                && matches!(expected, ValueType::Handle | ValueType::Resource))
        {
            return Err("canonical member requires exact declared type".into());
        }
    } else if !expected.can_cast_from(&value.value_type()) {
        return Err("canonical full type/source differs".into());
    }
    let mut result = Dry {
        canonical: true,
        retained: std::mem::size_of::<Value>(),
        copy: 0,
        rebuilds: 0,
    };
    if let Some(number) = numeric_number(numeric, value)?
        && let Value::Float(actual) = value
        && actual.to_bits() != number.to_bits()
    {
        result.canonical = false;
        result.rebuilds = 1;
    }
    match value {
        Value::Str(s) | Value::Text(s) | Value::Name(s) | Value::Object(s) => {
            if s.capacity() > 1024 * 1024 || s.len() > limits.bytes.min(1024 * 1024) {
                return Err("canonical String capacity/value budget exceeded".into());
            }
            result.retained = result
                .retained
                .checked_add(s.capacity())
                .ok_or("canonical retained overflow")?;
        }
        Value::Float(n) if !n.is_finite() => return Err("canonical non-finite number".into()),
        Value::Color(v) if v.iter().any(|n| !n.is_finite()) => {
            return Err("canonical non-finite color".into());
        }
        Value::Vector(v) if v.iter().any(|n| !n.is_finite()) => {
            return Err("canonical non-finite vector".into());
        }
        Value::Array(array) => {
            let (key, decl) = table
                .get_key_value(&array.ty)
                .ok_or("canonical array missing table key")?;
            let CompiledTypeDeclaration::Array {
                element,
                max_items,
                element_numeric,
            } = decl
            else {
                return Err("canonical array shape differs".into());
            };
            if array.items.len() > *max_items as usize || array.items.len() > 4096 {
                return Err("canonical array bound exceeded".into());
            }
            result.canonical = same_allocation(key, &array.ty);
            result.retained += std::mem::size_of::<TypeKey>();
            let mut children_copy = 0usize;
            let mut child_rebuilds = 0usize;
            for item in array.items.iter() {
                let child = dry_value(
                    table,
                    element,
                    item,
                    depth + 1,
                    nodes,
                    logical_bytes,
                    limits,
                    element_numeric.as_ref(),
                )?;
                result.retained = result
                    .retained
                    .checked_add(child.retained)
                    .ok_or("canonical retained overflow")?;
                result.canonical &= child.canonical;
                children_copy = children_copy
                    .checked_add(if child.canonical {
                        scalar_copy(item)
                    } else {
                        child.copy
                    })
                    .ok_or("canonical copy overflow")?;
                child_rebuilds += child.rebuilds;
            }
            if !result.canonical {
                result.rebuilds = 1 + child_rebuilds;
                result.copy = std::mem::size_of::<TypedArrayValue>() + 64;
                if child_rebuilds > 0 {
                    result.copy = result
                        .copy
                        .checked_add(array.items.len() * std::mem::size_of::<Value>() + 64)
                        .and_then(|n| n.checked_add(children_copy))
                        .ok_or("canonical copy overflow")?;
                }
            }
        }
        Value::Struct(record) => {
            let (key, decl) = table
                .get_key_value(&record.ty)
                .ok_or("canonical record missing table key")?;
            let CompiledTypeDeclaration::Struct { fields } = decl else {
                return Err("canonical record shape differs".into());
            };
            if record.fields.len() != fields.len()
                || record.fields.len() > 256
                || record.fields.keys().ne(fields.keys())
            {
                return Err("canonical record fields differ".into());
            }
            result.canonical = same_allocation(key, &record.ty);
            result.retained += std::mem::size_of::<TypeKey>()
                + record.fields.len() * (std::mem::size_of::<FieldId>() + 32);
            let mut children_copy = 0usize;
            let mut child_rebuilds = 0usize;
            for (id, field) in fields {
                let item = &record.fields[id];
                let child = dry_value(
                    table,
                    &field.data_type,
                    item,
                    depth + 1,
                    nodes,
                    logical_bytes,
                    limits,
                    field.numeric.as_ref(),
                )?;
                result.retained = result
                    .retained
                    .checked_add(child.retained)
                    .ok_or("canonical retained overflow")?;
                result.canonical &= child.canonical;
                children_copy = children_copy
                    .checked_add(if child.canonical {
                        scalar_copy(item)
                    } else {
                        child.copy
                    })
                    .ok_or("canonical copy overflow")?;
                child_rebuilds += child.rebuilds;
            }
            if !result.canonical {
                result.rebuilds = 1 + child_rebuilds;
                result.copy = std::mem::size_of::<TypedStructValue>()
                    + 64
                    + record.fields.len() * (std::mem::size_of::<(FieldId, Value)>() + 96);
                result.copy = result
                    .copy
                    .checked_add(children_copy)
                    .ok_or("canonical copy overflow")?;
            }
        }
        Value::Enum(value) => {
            let (key, decl) = table
                .get_key_value(&value.ty)
                .ok_or("canonical enum missing table key")?;
            if !matches!(decl,CompiledTypeDeclaration::Enum{variants}if variants.contains_key(&value.variant))
            {
                return Err("canonical enum variant differs".into());
            }
            result.retained += std::mem::size_of::<TypeKey>() + std::mem::size_of::<VariantId>();
            result.canonical = same_allocation(key, &value.ty);
            if !result.canonical {
                result.rebuilds = 1;
                result.copy = std::mem::size_of::<TypedEnumValue>() + 64;
            }
        }
        Value::Bytes(bytes) => {
            if bytes.len() > 8 * 1024 * 1024 {
                return Err("canonical Bytes block budget exceeded".into());
            }
            *logical_bytes = logical_bytes
                .checked_add(bytes.len())
                .filter(|n| *n <= 16 * 1024 * 1024)
                .ok_or("canonical Bytes collection processing budget exceeded")?;
        }
        _ => {}
    }
    if matches!(value, Value::Array(_) | Value::Struct(_) | Value::Enum(_))
        && result.retained > limits.bytes.min(1024 * 1024)
    {
        return Err("canonical value capacity budget exceeded".into());
    }
    Ok(result)
}
