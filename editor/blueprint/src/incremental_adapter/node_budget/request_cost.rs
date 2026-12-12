//! Native request reservation for operations accepting arbitrary semantic values.
//! Walk borrowed inputs only. JSON witnesses and sparse moves have different layouts.
use super::super::cost_math::{add, btree_bytes, mul, semantic_ref_native, text_bytes};
use super::*;
use cell_semantics::SemanticName;

pub(super) fn native(
    request: &SemanticActionRequest,
    depth_error: &'static str,
    field_sum: fn(&[u64]) -> Result<u64, ProjectCommandError>,
) -> Result<u64, ProjectCommandError> {
    let header = sum(&[
        size_of::<SemanticActionRequest>() as u64 + 256,
        semantic_ref_native(&request.target)?,
        text_bytes(request.operation.as_str().len())?,
        btree_bytes::<SemanticName, SemanticValue>(request.arguments.len() as u64)?,
    ])?;
    Layout {
        depth_error,
        field_sum,
    }
    .fields(header, &request.arguments, 0)
}

struct Layout {
    depth_error: &'static str,
    // Keep the caller's overflow diagnostic for key/value accumulation.
    field_sum: fn(&[u64]) -> Result<u64, ProjectCommandError>,
}

impl Layout {
    fn fields(
        &self,
        mut bytes: u64,
        fields: &BTreeMap<SemanticName, SemanticValue>,
        depth: usize,
    ) -> Result<u64, ProjectCommandError> {
        for (key, value) in fields {
            bytes = (self.field_sum)(&[
                bytes,
                text_bytes(key.as_str().len())?,
                self.value(value, depth)?,
            ])?;
        }
        Ok(bytes)
    }

    fn value(&self, value: &SemanticValue, depth: usize) -> Result<u64, ProjectCommandError> {
        if depth > 64 {
            return Err(invalid(self.depth_error));
        }
        let owned = match value {
            SemanticValue::Null
            | SemanticValue::Bool(_)
            | SemanticValue::Integer(_)
            | SemanticValue::Number(_) => 0,
            SemanticValue::Text(text) => text_bytes(text.len())?,
            SemanticValue::Reference(reference) => semantic_ref_native(reference)?,
            SemanticValue::List(items) => {
                let mut bytes = add(
                    256,
                    mul(items.len() as u64, size_of::<SemanticValue>() as u64)?,
                )?;
                for item in items {
                    bytes = add(bytes, self.value(item, depth + 1)?)?;
                }
                bytes
            }
            SemanticValue::Object(fields) => self.fields(
                btree_bytes::<SemanticName, SemanticValue>(fields.len() as u64)?,
                fields,
                depth + 1,
            )?,
        };
        add(size_of::<SemanticValue>() as u64 + 64, owned)
    }
}

#[cfg(test)]
#[path = "request_cost_tests.rs"]
mod tests;
