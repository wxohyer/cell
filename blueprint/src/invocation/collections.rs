use super::*;
impl ProgramInvocation {
    pub(super) fn compute_collection(
        &self,
        node: &Node,
        inputs: &HashMap<String, Value>,
    ) -> Result<Value, String> {
        use crate::{TypedArrayValue, TypedEnumValue, TypedStructValue};
        let table = &self.program.types;
        let index = |inputs: &HashMap<String, Value>| -> Result<usize, String> {
            usize::try_from(
                inputs
                    .get("index")
                    .and_then(Value::as_i64)
                    .ok_or("array index must be integer")?,
            )
            .map_err(|_| "array index must be nonnegative".into())
        };
        let charge = |cost: crate::ValueVisitCost,
                      constructor: Option<&crate::TypeKey>|
         -> Result<(), String> {
            for _ in 0..cost.nodes {
                self.budget.step()?;
            }
            // Numeric constructors may rebuild a path after the first owned copy.
            // Reserve a conservative complete second payload and bounded recipe scratch
            // before that first clone; the sealed Core scan still validates the exact cost.
            let scratch = if constructor.is_some_and(|key| crate::type_requires_numeric(table, key))
            {
                cost.nodes
                    .checked_mul(crate::canonical_recipe_scratch_bytes())
                    .and_then(|n| n.checked_add(cost.bytes))
                    .and_then(|n| n.checked_add(256))
                    .filter(|n| *n <= 16 * 1024 * 1024)
                    .ok_or("numeric constructor scratch budget exceeded")?
            } else {
                0
            };
            self.budget.retain(
                cost.bytes
                    .checked_add(scratch)
                    .ok_or("numeric constructor capacity overflow")?
                    .checked_add(node.id.len())
                    .ok_or("collection copy budget overflow")?,
            )
        };
        let cost_of = |value: &Value| crate::visit_value(value, Default::default(), |_| Ok(()));
        let reserve_refs = |count: usize, fields: bool| -> Result<(), String> {
            if count > if fields { 256 } else { 4096 } {
                return Err("collection snapshot bound exceeded".into());
            }
            self.budget.retain(if fields {
                crate::run_support::private_rows_bytes::<(blueprint_definition::FieldId, &Value)>(
                    count, 0,
                )?
            } else {
                crate::run_support::private_rows_bytes::<&Value>(count, 0)?
            })
        };
        Ok(match &node.kind {
            NodeKind::ArrayMake { ty, count, .. } => {
                if *count > 256 {
                    return Err("array make bound exceeded".into());
                }
                reserve_refs(*count as usize, false)?;
                for index in 0..*count {
                    if !inputs.contains_key(&format!("item{index}")) {
                        return Err("array item missing".into());
                    }
                }
                let mut items = Vec::new();
                items
                    .try_reserve_exact(*count as usize)
                    .map_err(|_| "array snapshot allocation failed")?;
                items.extend((0..*count).map(|i| &inputs[&format!("item{i}")]));
                let cost = TypedArrayValue::preflight(table, ty, &items)?;
                charge(cost, Some(ty))?;
                #[cfg(test)]
                crate::controlled_value::record_composite_copy_attempt();
                let mut owned = Vec::new();
                owned
                    .try_reserve_exact(*count as usize)
                    .map_err(|_| "array copy allocation failed")?;
                owned.extend(items.into_iter().cloned());
                Value::Array(TypedArrayValue::new(table, ty.clone(), owned)?)
            }
            NodeKind::ArrayGet { ty, .. } => {
                let Value::Array(array) = &inputs["array"] else {
                    return Err("typed array expected".into());
                };
                if array.ty() != ty {
                    return Err("array exact type differs".into());
                }
                let item = array
                    .items()
                    .get(index(inputs)?)
                    .ok_or("array index out of bounds")?;
                charge(cost_of(item)?, None)?;
                item.clone()
            }
            NodeKind::ArraySet { ty, .. } => {
                let Value::Array(array) = &inputs["array"] else {
                    return Err("typed array expected".into());
                };
                if array.ty() != ty {
                    return Err("array exact type differs".into());
                }
                let index = index(inputs)?;
                if index >= array.items().len() {
                    return Err("array index out of bounds".into());
                }
                let replacement = &inputs["value"];
                reserve_refs(array.items().len(), false)?;
                let mut items = Vec::new();
                items
                    .try_reserve_exact(array.items().len())
                    .map_err(|_| "array snapshot allocation failed")?;
                items.extend(
                    array
                        .items()
                        .iter()
                        .enumerate()
                        .map(|(i, item)| if i == index { replacement } else { item }),
                );
                charge(TypedArrayValue::preflight(table, ty, &items)?, Some(ty))?;
                Value::Array(array.with_item(table, index, replacement.clone())?)
            }
            NodeKind::StructMake { ty, fields } => {
                reserve_refs(fields.len(), true)?;
                for field in fields.keys() {
                    if !inputs.contains_key(&field.to_string()) {
                        return Err("struct field missing".into());
                    }
                }
                let mut borrowed = Vec::new();
                borrowed
                    .try_reserve_exact(fields.len())
                    .map_err(|_| "struct snapshot allocation failed")?;
                borrowed.extend(
                    fields
                        .keys()
                        .map(|field| (*field, &inputs[&field.to_string()])),
                );
                charge(TypedStructValue::preflight(table, ty, &borrowed)?, Some(ty))?;
                #[cfg(test)]
                crate::controlled_value::record_composite_copy_attempt();
                Value::Struct(TypedStructValue::new(
                    table,
                    ty.clone(),
                    borrowed
                        .into_iter()
                        .map(|(id, value)| (id, value.clone()))
                        .collect(),
                )?)
            }
            NodeKind::StructGet { ty, field, .. } => {
                let Value::Struct(value) = &inputs["struct"] else {
                    return Err("typed struct expected".into());
                };
                if value.ty() != ty {
                    return Err("struct exact type differs".into());
                }
                let field = value.fields().get(field).ok_or("struct field undeclared")?;
                charge(cost_of(field)?, None)?;
                field.clone()
            }
            NodeKind::StructSet { ty, field, .. } => {
                let Value::Struct(value) = &inputs["struct"] else {
                    return Err("typed struct expected".into());
                };
                if value.ty() != ty {
                    return Err("struct exact type differs".into());
                }
                if !value.fields().contains_key(field) {
                    return Err("struct field undeclared".into());
                }
                let replacement = &inputs["value"];
                reserve_refs(value.fields().len(), true)?;
                let mut borrowed = Vec::new();
                borrowed
                    .try_reserve_exact(value.fields().len())
                    .map_err(|_| "struct snapshot allocation failed")?;
                borrowed.extend(
                    value
                        .fields()
                        .iter()
                        .map(|(id, item)| (*id, if id == field { replacement } else { item })),
                );
                charge(TypedStructValue::preflight(table, ty, &borrowed)?, Some(ty))?;
                Value::Struct(value.with_field(table, *field, replacement.clone())?)
            }
            NodeKind::EnumConst { ty, variant } => {
                crate::validate_type_table(table)?;
                if !matches!(table.get(ty), Some(crate::CompiledTypeDeclaration::Enum { variants }) if variants.contains_key(variant))
                {
                    return Err("typed value shape/variant differs from declaration".into());
                }
                charge(
                    crate::ValueVisitCost {
                        bytes: std::mem::size_of::<Value>()
                            + std::mem::size_of::<crate::TypeKey>()
                            + std::mem::size_of::<blueprint_definition::VariantId>(),
                        nodes: 1,
                        depth: 1,
                        logical_bytes: 0,
                    },
                    None,
                )?;
                Value::Enum(TypedEnumValue::new(table, ty.clone(), *variant)?)
            }
            NodeKind::EnumIs { ty, variant } => {
                let Value::Enum(value) = &inputs["in"] else {
                    return Err("typed enum expected".into());
                };
                if value.ty() != ty {
                    return Err("enum exact type differs".into());
                }
                let result = Value::Bool(value.variant() == *variant);
                charge(cost_of(&result)?, None)?;
                result
            }
            _ => return Err("not a collection operation".into()),
        })
    }
    pub(super) fn advance_iteration(&mut self) -> Result<(), String> {
        let index = self.frames.len() - 1;
        let (body, item, ordinal) = {
            let iteration = self.frames[index]
                .iteration
                .as_ref()
                .ok_or("ForEach iteration state missing")?;
            let item = iteration.array.items().get(iteration.index);
            if let Some(value) = item {
                self.budget.retain(value_bytes(value))?;
            }
            (iteration.body, item.cloned(), iteration.index)
        };
        if let Some(item) = item {
            if self.frames.len() >= self.limits.depth {
                return Err("ForEach call depth exhausted".into());
            }
            let entry = self.prepared.entry_directory(body)?.entry.clone();
            let graph = self
                .program
                .graphs
                .get(&entry.graph)
                .ok_or("ForEach body graph missing")?
                .clone();
            self.budget
                .retain(crate::run_support::private_rows_bytes::<(PortId, Value)>(
                    entry.inputs.len(),
                    0,
                )?)?;
            let mut args = NamedValues::new();
            for port in &entry.inputs {
                self.budget.retain(value_bytes(&item))?;
                args.insert(
                    port.id,
                    match port.name.as_str() {
                        "item" => item.clone(),
                        "index" => Value::Int(ordinal as i64),
                        _ => return Err("ForEach body needs item/index ports".into()),
                    },
                );
            }
            let mut child = Frame::new(
                Some(body),
                graph,
                entry,
                matches!(body, EntryKey::Function(_)) || self.frames[index].function,
                self.frames[index].pure_context,
                args,
                self.budget.clone(),
                &self.prepared,
            )?;
            child.iteration_return = true;
            self.frames.push(child);
            return Ok(());
        }
        let iteration = self.frames[index]
            .iteration
            .take()
            .ok_or("ForEach iteration state missing")?;
        let cursor = self.make_debug_cursor(
            self.frames[index].id,
            self.frames[index].graph_id,
            &iteration.evaluation.node.id,
            iteration.evaluation.ordinal,
            crate::DebugPhase::AfterEffect,
        );
        let count = Value::Int(iteration.array.items().len() as i64);
        self.budget.retain(value_bytes(&count))?;
        let values = BTreeMap::from([("count".into(), count)]);
        self.reserve_evaluation_aliases(&values)?;
        Self::finish_evaluation(
            &mut self.frames[index],
            iteration.evaluation,
            values,
            "completed",
        );
        self.debug_checkpoint(cursor, true)?;
        Ok(())
    }
}
