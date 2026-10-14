//! One borrowed validation/normalization contract for library data literals.
//! The caller supplies the actual immutable declaration authority and address;
//! these functions never create a Definition, source or execution permission.
use super::*;
use crate::{
    AuthorTypeContext, DefinitionError, DefinitionLimits, PinType,
    normalize_author_value_with_context, validate_author_value_with_context,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibraryAuthorValueLimits {
    pub value_bytes: usize,
    pub nodes: usize,
    pub depth: usize,
    pub string_bytes: usize,
}
impl Default for LibraryAuthorValueLimits {
    fn default() -> Self {
        Self {
            value_bytes: 1024 * 1024,
            nodes: 16384,
            depth: 32,
            string_bytes: 64 * 1024,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LibraryAuthorValueCost {
    pub bytes: usize,
    pub nodes: usize,
    pub text_bytes: usize,
}
/// Planned clone capacity: empty slack in a source Vec/String is not copied.
/// The map row allowance includes a sparsely occupied BTree allocation.
pub fn library_author_value_copy_cost(
    value: &AuthorValue,
    limits: LibraryAuthorValueLimits,
) -> Result<LibraryAuthorValueCost, DefinitionError> {
    let max = LibraryAuthorValueLimits::default();
    if limits.value_bytes > max.value_bytes
        || limits.nodes > max.nodes
        || limits.depth > max.depth
        || limits.string_bytes > max.string_bytes
    {
        return Err(DefinitionError::Budget);
    }
    fn walk(
        v: &AuthorValue,
        depth: usize,
        l: LibraryAuthorValueLimits,
        c: &mut LibraryAuthorValueCost,
    ) -> Result<(), DefinitionError> {
        c.nodes = c.nodes.checked_add(1).ok_or(DefinitionError::Budget)?;
        if c.nodes > l.nodes || depth > l.depth {
            return Err(DefinitionError::Budget);
        }
        c.bytes = c
            .bytes
            .checked_add(std::mem::size_of::<AuthorValue>())
            .ok_or(DefinitionError::Budget)?;
        match v {
            AuthorValue::String(s) | AuthorValue::Text(s) | AuthorValue::Name(s) => {
                if s.len() > l.string_bytes {
                    return Err(DefinitionError::Budget);
                }
                c.text_bytes = c
                    .text_bytes
                    .checked_add(s.len())
                    .ok_or(DefinitionError::Budget)?;
                c.bytes = c
                    .bytes
                    .checked_add(s.len())
                    .ok_or(DefinitionError::Budget)?;
            }
            AuthorValue::Array { items, .. } => {
                if items.len() > 4096 {
                    return Err(DefinitionError::Budget);
                }
                for item in items {
                    walk(item, depth + 1, l, c)?;
                }
            }
            AuthorValue::Struct { fields, .. } => {
                if fields.len() > 256 {
                    return Err(DefinitionError::Budget);
                }
                c.bytes = c
                    .bytes
                    .checked_add(
                        fields
                            .len()
                            .checked_mul(2048 + std::mem::size_of::<FieldId>())
                            .ok_or(DefinitionError::Budget)?,
                    )
                    .ok_or(DefinitionError::Budget)?;
                for item in fields.values() {
                    walk(item, depth + 1, l, c)?;
                }
            }
            AuthorValue::Binding(_) | AuthorValue::None => {
                return Err(DefinitionError::InvalidValue);
            }
            _ => {}
        }
        if c.bytes > l.value_bytes {
            return Err(DefinitionError::Budget);
        }
        Ok(())
    }
    let mut cost = LibraryAuthorValueCost::default();
    walk(value, 0, limits, &mut cost)?;
    Ok(cost)
}
fn invalid(error: DefinitionError) -> LibraryValidationError {
    LibraryValidationError::new(
        if error == DefinitionError::Budget {
            LibraryErrorCode::BudgetExceeded
        } else {
            LibraryErrorCode::InvalidValue
        },
        "value",
        error.to_string(),
    )
}
pub fn library_field_pin_type(ty: ScalarType) -> Result<PinType, LibraryValidationError> {
    Ok(match ty {
        ScalarType::Boolean => PinType::Boolean,
        ScalarType::Integer => PinType::Integer,
        ScalarType::Number | ScalarType::Number32 => PinType::Number,
        ScalarType::String => PinType::String,
        ScalarType::Color => PinType::Color,
        ScalarType::Vector => PinType::Vector,
        ScalarType::Named(id) => PinType::NamedType(id),
        ScalarType::Bytes => {
            return Err(LibraryValidationError::new(
                LibraryErrorCode::InvalidType,
                "value",
                "Bytes cannot be an author literal",
            ));
        }
    })
}
pub fn validate_library_author_field(
    value: &AuthorValue,
    expected: PinType,
    ty: ScalarType,
    constraints: &ScalarConstraints,
    context: AuthorTypeContext<'_>,
    limits: LibraryAuthorValueLimits,
) -> Result<LibraryAuthorValueCost, LibraryValidationError> {
    let cost = library_author_value_copy_cost(value, limits).map_err(invalid)?;
    let local = library_field_pin_type(ty)?;
    let compatible = match (ty, expected) {
        (
            ScalarType::Named(id),
            PinType::NamedType(actual)
            | PinType::LibraryType {
                type_id: actual, ..
            }
            | PinType::ImportedLibraryType {
                type_id: actual, ..
            },
        ) => id == actual,
        _ => local == expected,
    };
    if !compatible {
        return Err(LibraryValidationError::new(
            LibraryErrorCode::InvalidType,
            "value",
            "field address differs from its library declaration",
        ));
    }
    if value.data_type() != Some(expected) {
        return Err(LibraryValidationError::new(
            LibraryErrorCode::InvalidType,
            "value",
            "literal type differs from the declared field address",
        ));
    }
    constraints.validate_for(ty)?;
    validate_author_value_with_context(
        value,
        expected,
        DefinitionLimits {
            ports: limits.nodes,
            text_bytes: limits.value_bytes,
            ..Default::default()
        },
        context,
    )
    .map_err(invalid)?;
    match value {
        AuthorValue::String(s) => constraints.validate_string_value(s)?,
        AuthorValue::Integer(v) => {
            constraints.validate_value(ty, &ScalarValue::Integer(*v))?;
        }
        AuthorValue::Number(v) => {
            constraints.validate_value(ty, &ScalarValue::Number(*v))?;
        }
        AuthorValue::Boolean(v) => {
            constraints.validate_value(ty, &ScalarValue::Boolean(*v))?;
        }
        _ => {}
    }
    Ok(cost)
}
pub fn normalize_library_author_field(
    value: &mut AuthorValue,
    expected: PinType,
    ty: ScalarType,
    constraints: &ScalarConstraints,
    context: AuthorTypeContext<'_>,
    limits: LibraryAuthorValueLimits,
) -> Result<LibraryAuthorValueCost, LibraryValidationError> {
    let cost = validate_library_author_field(value, expected, ty, constraints, context, limits)?;
    normalize_author_value_with_context(
        value,
        expected,
        DefinitionLimits {
            ports: limits.nodes,
            text_bytes: limits.value_bytes,
            ..Default::default()
        },
        context,
    )
    .map_err(invalid)?;
    match value {
        AuthorValue::Integer(v) => {
            if let ScalarValue::Integer(n) =
                constraints.validate_value(ty, &ScalarValue::Integer(*v))?
            {
                *v = n;
            }
        }
        AuthorValue::Number(v) => {
            if let ScalarValue::Number(n) =
                constraints.validate_value(ty, &ScalarValue::Number(*v))?
            {
                *v = n;
            }
        }
        _ => {}
    }
    fn zeros(v: &mut AuthorValue) {
        match v {
            AuthorValue::Number(n) => {
                if *n == 0.0 {
                    *n = 0.0;
                }
            }
            AuthorValue::Color(c) => {
                for n in c {
                    if *n == 0.0 {
                        *n = 0.0;
                    }
                }
            }
            AuthorValue::Vector(c) => {
                for n in c {
                    if *n == 0.0 {
                        *n = 0.0;
                    }
                }
            }
            AuthorValue::Array { items, .. } => {
                for v in items {
                    zeros(v);
                }
            }
            AuthorValue::Struct { fields, .. } => {
                for v in fields.values_mut() {
                    zeros(v);
                }
            }
            _ => {}
        }
    }
    zeros(value);
    Ok(cost)
}
impl LibrarySpec {
    /// Validate the complete declaration/default corpus before changing any
    /// member. The existing value maps remain the only author authority.
    pub fn normalize_author_defaults(&mut self) -> Result<(), LibraryValidationError> {
        self.validate(Default::default())?;
        let context = AuthorTypeContext::Library(&self.types);
        for function in &mut self.functions {
            for (ty, c, v) in function
                .inputs
                .iter_mut()
                .chain(&mut function.outputs)
                .map(|p| (p.value_type, &p.constraints, p.default.as_mut()))
                .chain(
                    function
                        .parameters
                        .iter_mut()
                        .map(|p| (p.value_type, &p.constraints, p.default.as_mut())),
                )
            {
                if let Some(v) = v {
                    normalize_library_author_field(
                        v,
                        library_field_pin_type(ty)?,
                        ty,
                        c,
                        context,
                        Default::default(),
                    )?;
                }
            }
        }
        Ok(())
    }
}
