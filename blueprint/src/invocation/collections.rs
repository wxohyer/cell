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
        Ok(match &node.kind {
            NodeKind::ArrayMake { ty, count, .. } => Value::Array(TypedArrayValue::new(
                table,
                *ty,
                (0..*count)
                    .map(|index| {
                        inputs
                            .get(&format!("item{index}"))
                            .cloned()
                            .ok_or("array item missing".to_owned())
                    })
                    .collect::<Result<_, _>>()?,
            )?),
            NodeKind::ArrayGet { ty, .. } => {
                let Value::Array(array) = &inputs["array"] else {
                    return Err("typed array expected".into());
                };
                if array.ty() != *ty {
                    return Err("array exact type differs".into());
                }
                array
                    .items()
                    .get(index(inputs)?)
                    .cloned()
                    .ok_or("array index out of bounds")?
            }
            NodeKind::ArraySet { ty, .. } => {
                let Value::Array(array) = &inputs["array"] else {
                    return Err("typed array expected".into());
                };
                if array.ty() != *ty {
                    return Err("array exact type differs".into());
                }
                Value::Array(array.with_item(table, index(inputs)?, inputs["value"].clone())?)
            }
            NodeKind::StructMake { ty, fields } => Value::Struct(TypedStructValue::new(
                table,
                *ty,
                fields
                    .keys()
                    .map(|field| {
                        inputs
                            .get(&field.to_string())
                            .cloned()
                            .map(|value| (*field, value))
                            .ok_or("struct field missing".to_owned())
                    })
                    .collect::<Result<_, _>>()?,
            )?),
            NodeKind::StructGet { ty, field, .. } => {
                let Value::Struct(value) = &inputs["struct"] else {
                    return Err("typed struct expected".into());
                };
                if value.ty() != *ty {
                    return Err("struct exact type differs".into());
                }
                value
                    .fields()
                    .get(field)
                    .cloned()
                    .ok_or("struct field undeclared")?
            }
            NodeKind::StructSet { ty, field, .. } => {
                let Value::Struct(value) = &inputs["struct"] else {
                    return Err("typed struct expected".into());
                };
                if value.ty() != *ty {
                    return Err("struct exact type differs".into());
                }
                Value::Struct(value.with_field(table, *field, inputs["value"].clone())?)
            }
            NodeKind::EnumConst { ty, variant } => {
                Value::Enum(TypedEnumValue::new(table, *ty, *variant)?)
            }
            NodeKind::EnumIs { ty, variant } => {
                let Value::Enum(value) = &inputs["in"] else {
                    return Err("typed enum expected".into());
                };
                if value.ty() != *ty {
                    return Err("enum exact type differs".into());
                }
                Value::Bool(value.variant() == *variant)
            }
            _ => return Err("not a collection operation".into()),
        })
    }
    pub(super) fn advance_iteration(&mut self) -> Result<(), String> {
        let index = self.frames.len() - 1;
        let (body, item, ordinal) = {
            let iteration = self.frames[index].iteration.as_ref().unwrap();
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
            let local_declarations = self.program.locals.get(&entry.graph);
            let mut child = Frame::new(
                Some(body),
                entry.graph,
                graph,
                entry,
                matches!(body, EntryKey::Function(_)) || self.frames[index].function,
                args,
                self.budget.clone(),
                None,
                local_declarations,
                &self.prepared,
            )?;
            child.iteration_return = true;
            self.frames.push(child);
            return Ok(());
        }
        let iteration = self.frames[index].iteration.take().unwrap();
        let cursor = self.make_debug_cursor(
            self.frames[index].id,
            self.frames[index].graph_id,
            &iteration.evaluation.node.id,
            iteration.evaluation.ordinal,
            crate::DebugPhase::AfterEffect,
        );
        let count = Value::Int(iteration.array.items().len() as i64);
        self.budget.retain(value_bytes(&count))?;
        self.finish_evaluation(
            iteration.evaluation,
            BTreeMap::from([("count".into(), count)]),
            "completed",
        )?;
        self.debug_checkpoint(cursor, true)?;
        Ok(())
    }
}
