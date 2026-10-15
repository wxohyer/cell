//! Bounded nominal author types. Runtime brands add the exact frozen source.
use crate::function_library::{
    strict_serde,
    strict_serde::{strict_map_struct, strict_tagged_enum},
};
use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const MAX_TYPE_DEPTH: usize = 32;
pub const MAX_TYPES: usize = 64;
pub const MAX_ARRAY_ITEMS: usize = 4096;
pub const MAX_TYPE_MEMBERS: usize = 256;
strict_map_struct! {
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TypeDeclaration {
    pub id: TypeId,
    pub name: String,
    pub body: TypeDeclarationKind,
}
}
strict_tagged_enum! {
#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum TypeDeclarationKind {
    Array => "array" {
        element: PinType,
        max_items: u32,
        #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "numeric_optional")]
        element_numeric: Option<NumericContract>,
    },
    Struct => "struct" {
        fields: Vec<StructFieldDeclaration>,
    },
    Enum => "enum" {
        variants: Vec<EnumVariantDeclaration>,
    },
}
}
strict_map_struct! {
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StructFieldDeclaration {
    pub id: FieldId,
    pub name: String,
    pub data_type: PinType,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "numeric_optional")]
    pub numeric: Option<NumericContract>,
}
}
strict_map_struct! {
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NumericContract {
    pub value_type: crate::function_library::ScalarType,
    pub constraints: crate::function_library::ScalarConstraints,
}
}
fn numeric_optional<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<NumericContract>, D::Error> {
    NumericContract::deserialize(d).map(Some)
}
impl NumericContract {
    /// A bounded legal suggestion; no clamping of user input is performed.
    pub fn suggested_value(&self) -> Result<crate::function_library::ScalarValue, DefinitionError> {
        use crate::function_library::{ScalarConstraints as C, ScalarType as T, ScalarValue as V};
        match self.value_type {
            T::Integer => {
                if let Ok(value) = self.normalize(&V::Integer(0)) {
                    return Ok(value);
                }
                let C::Integer { min, max } = &self.constraints else {
                    return Err(DefinitionError::InvalidValue);
                };
                let value = if min.is_some_and(|v| v > 0) {
                    *min
                } else {
                    *max
                }
                .ok_or(DefinitionError::InvalidValue)?;
                self.normalize(&V::Integer(value))
            }
            T::Number | T::Number32 => {
                if let Ok(value) = self.normalize(&V::Number(0.0)) {
                    return Ok(value);
                }
                let C::Number { min, max } = &self.constraints else {
                    return Err(DefinitionError::InvalidValue);
                };
                let value = if min.is_some_and(|v| v > 0.0) {
                    *min
                } else {
                    *max
                }
                .ok_or(DefinitionError::InvalidValue)?;
                let value = if self.value_type == T::Number32 {
                    let mut rounded = value as f32;
                    if !rounded.is_finite() {
                        return Err(DefinitionError::InvalidValue);
                    }
                    if min.is_some_and(|v| f64::from(rounded) < v) {
                        rounded = rounded.next_up();
                    }
                    if max.is_some_and(|v| f64::from(rounded) > v) {
                        rounded = rounded.next_down();
                    }
                    f64::from(rounded)
                } else {
                    value
                };
                self.normalize(&V::Number(value))
            }
            _ => Err(DefinitionError::InvalidValue),
        }
    }
    /// The existing scalar policy is the only numeric admission and normalization policy.
    pub fn validate_for(&self, ty: PinType) -> Result<(), DefinitionError> {
        use crate::function_library::ScalarType as S;
        if !matches!(
            (ty, self.value_type),
            (PinType::Integer, S::Integer) | (PinType::Number, S::Number | S::Number32)
        ) {
            return Err(DefinitionError::InvalidValue);
        }
        self.constraints
            .validate_for(self.value_type)
            .map_err(|_| DefinitionError::InvalidValue)
    }
    pub fn normalize(
        &self,
        value: &crate::function_library::ScalarValue,
    ) -> Result<crate::function_library::ScalarValue, DefinitionError> {
        let ty = match self.value_type {
            crate::function_library::ScalarType::Integer => PinType::Integer,
            crate::function_library::ScalarType::Number
            | crate::function_library::ScalarType::Number32 => PinType::Number,
            _ => return Err(DefinitionError::InvalidValue),
        };
        self.validate_for(ty)?;
        self.constraints
            .validate_value(self.value_type, value)
            .map_err(|_| DefinitionError::InvalidValue)
    }
}
strict_map_struct! {
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnumVariantDeclaration {
    pub id: VariantId,
    pub name: String,
}
}
fn invalid(text: &str) -> DefinitionError {
    DefinitionError::InvalidDeclaration(text.into())
}
fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 1024
}
fn local_child(ty: PinType) -> Result<Option<TypeId>, DefinitionError> {
    match ty {
        PinType::NamedType(id) => Ok(Some(id)),
        PinType::ImportedType { .. }
        | PinType::LibraryType { .. }
        | PinType::ImportedLibraryType { .. }
        | PinType::Flow => Err(invalid("type tables require local data types")),
        _ => Ok(None),
    }
}
pub fn validate_type_table(
    types: &[TypeDeclaration],
    limits: DefinitionLimits,
) -> Result<(), DefinitionError> {
    if types.len() > limits.declarations.min(MAX_TYPES) {
        return Err(DefinitionError::Budget);
    }
    let mut table = BTreeMap::new();
    let mut all = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut bytes = 0usize;
    let mut members = 0usize;
    for declaration in types {
        if !all.insert(*declaration.id.as_raw())
            || table.insert(declaration.id, declaration).is_some()
        {
            return Err(DefinitionError::DuplicateIdentity);
        }
        if !valid_name(&declaration.name) || !names.insert(&declaration.name) {
            return Err(invalid("type name empty or duplicate"));
        }
        bytes = bytes.saturating_add(declaration.name.len());
        match &declaration.body {
            TypeDeclarationKind::Array {
                element,
                max_items,
                element_numeric,
            } => {
                local_child(*element)?;
                if let Some(numeric) = element_numeric {
                    numeric.validate_for(*element)?;
                }
                if *max_items == 0 || *max_items as usize > MAX_ARRAY_ITEMS {
                    return Err(DefinitionError::Budget);
                }
            }
            TypeDeclarationKind::Struct { fields } => {
                if fields.len() > MAX_TYPE_MEMBERS {
                    return Err(DefinitionError::Budget);
                }
                let mut labels = BTreeSet::new();
                for field in fields {
                    local_child(field.data_type)?;
                    if let Some(numeric) = &field.numeric {
                        numeric.validate_for(field.data_type)?;
                    }
                    if !valid_name(&field.name) || !labels.insert(&field.name) {
                        return Err(invalid("struct field name empty or duplicate"));
                    }
                    if !all.insert(*field.id.as_raw()) {
                        return Err(DefinitionError::DuplicateIdentity);
                    }
                    bytes = bytes.saturating_add(field.name.len());
                    members = members.saturating_add(1);
                }
            }
            TypeDeclarationKind::Enum { variants } => {
                if variants.is_empty() || variants.len() > MAX_TYPE_MEMBERS {
                    return Err(DefinitionError::Budget);
                }
                let mut labels = BTreeSet::new();
                for variant in variants {
                    if !valid_name(&variant.name) || !labels.insert(&variant.name) {
                        return Err(invalid("enum variant name empty or duplicate"));
                    }
                    if !all.insert(*variant.id.as_raw()) {
                        return Err(DefinitionError::DuplicateIdentity);
                    }
                    bytes = bytes.saturating_add(variant.name.len());
                    members = members.saturating_add(1);
                }
            }
        }
    }
    if bytes > limits.text_bytes || members > limits.ports {
        return Err(DefinitionError::Budget);
    }
    for root in types {
        let mut work = vec![(root.id, 0usize, false)];
        let mut active = BTreeSet::new();
        let mut done = BTreeSet::new();
        while let Some((id, depth, exit)) = work.pop() {
            if depth > MAX_TYPE_DEPTH {
                return Err(DefinitionError::Budget);
            }
            if exit {
                active.remove(&id);
                done.insert(id);
                continue;
            }
            if done.contains(&id) {
                continue;
            }
            if !active.insert(id) {
                return Err(invalid("recursive type declarations are unsupported"));
            }
            let declaration = table
                .get(&id)
                .ok_or_else(|| invalid("named type declaration missing"))?;
            work.push((id, depth, true));
            let children: Vec<_> = match &declaration.body {
                TypeDeclarationKind::Array { element, .. } => vec![*element],
                TypeDeclarationKind::Struct { fields } => {
                    fields.iter().map(|f| f.data_type).collect()
                }
                TypeDeclarationKind::Enum { .. } => vec![],
            };
            for child in children {
                if let Some(id) = local_child(child)? {
                    work.push((id, depth + 1, false));
                }
            }
        }
    }
    Ok(())
}
/// The one existing declaration shape, restricted to the library's pure closed data family.
pub fn validate_library_type_table(
    types: &[TypeDeclaration],
    limits: DefinitionLimits,
) -> Result<(), DefinitionError> {
    validate_type_table(types, limits)?;
    for declaration in types {
        let children: Vec<PinType> = match &declaration.body {
            TypeDeclarationKind::Array { element, .. } => vec![*element],
            TypeDeclarationKind::Struct { fields } => fields.iter().map(|f| f.data_type).collect(),
            TypeDeclarationKind::Enum { .. } => vec![],
        };
        if children.iter().any(|ty| {
            !matches!(
                ty,
                PinType::Boolean
                    | PinType::Integer
                    | PinType::Number
                    | PinType::String
                    | PinType::Text
                    | PinType::Name
                    | PinType::Color
                    | PinType::Vector
                    | PinType::NamedType(_)
            )
        }) {
            return Err(invalid(
                "library types must contain only pure local data leaves",
            ));
        }
    }
    Ok(())
}

impl BlueprintDefinition {
    /// Validate the whole candidate before mutating any leaf. Only explicit member
    /// contracts normalize; ordinary existing Definition leaves retain their policy.
    pub fn normalize_author_value(
        &self,
        value: &mut AuthorValue,
        ty: PinType,
        limits: DefinitionLimits,
    ) -> Result<(), DefinitionError> {
        normalize_author_value_with_context(value, ty, limits, AuthorTypeContext::Definition(self))
    }
    pub fn type_declaration(&self, ty: PinType) -> Result<&TypeDeclaration, DefinitionError> {
        let (table, id) = match ty {
            PinType::NamedType(id) => (&self.types, id),
            PinType::ImportedType { import, type_id } => {
                let signature = &self
                    .imports
                    .iter()
                    .find(|i| i.id == import)
                    .ok_or_else(|| invalid("type import missing"))?
                    .signature;
                let address = signature.unique_definition_type_address(type_id)?;
                let contract = signature.type_contract(address)?;
                let table = contract.declarations();
                return table
                    .iter()
                    .find(|t| t.id == type_id)
                    .ok_or_else(|| invalid("imported type missing"));
            }
            PinType::LibraryType { .. } | PinType::ImportedLibraryType { .. } => {
                let (import, id) = self.library_type_import(ty)?;
                return import
                    .library
                    .types
                    .iter()
                    .find(|t| t.id == id)
                    .ok_or_else(|| invalid("library type missing"));
            }
            _ => return Err(invalid("nominal type required")),
        };
        table
            .iter()
            .find(|t| t.id == id)
            .ok_or_else(|| invalid("named type missing from its source"))
    }
    pub fn validate_author_value(
        &self,
        value: &AuthorValue,
        ty: PinType,
        limits: DefinitionLimits,
    ) -> Result<(), DefinitionError> {
        validate_author_value_with_context(value, ty, limits, AuthorTypeContext::Definition(self))
    }
}
pub fn qualify_child(child: PinType, parent: PinType) -> PinType {
    match (child, parent) {
        (PinType::NamedType(type_id), PinType::ImportedType { import, .. }) => {
            PinType::ImportedType { import, type_id }
        }
        (PinType::NamedType(type_id), PinType::LibraryType { import, .. }) => {
            PinType::LibraryType { import, type_id }
        }
        (
            PinType::NamedType(type_id),
            PinType::ImportedLibraryType {
                import, library, ..
            },
        ) => PinType::ImportedLibraryType {
            import,
            library,
            type_id,
        },
        _ => child,
    }
}

impl BlueprintDefinition {
    pub fn validate_type_reference(&self, ty: PinType) -> Result<(), DefinitionError> {
        if matches!(
            ty,
            PinType::NamedType(_)
                | PinType::ImportedType { .. }
                | PinType::LibraryType { .. }
                | PinType::ImportedLibraryType { .. }
        ) {
            self.type_declaration(ty)?;
        }
        Ok(())
    }
    pub fn validate_all_type_references(&self) -> Result<(), DefinitionError> {
        for local in self.graphs.iter().flat_map(|g| &g.locals) {
            self.validate_type_reference(local.data_type)?;
        }
        for variable in &self.variables {
            self.validate_type_reference(variable.data_type)?;
        }
        for port in self.events.iter().flat_map(|e| &e.parameters).chain(
            self.interfaces
                .iter()
                .flat_map(|e| e.inputs.iter().chain(&e.outputs)),
        ) {
            self.validate_type_reference(port.data_type)?;
        }
        for node in self.graphs.iter().flat_map(|g| &g.data.nodes) {
            for pin in &node.dynamic_pins {
                self.validate_type_reference(pin.data_type)?;
            }
        }
        Ok(())
    }
}

/// Pure controlled declaration copy uses the same persistent role derivation as
/// the definition identity map. It never rewrites an external source namespace.
pub fn remap_type_declarations(types: &mut [TypeDeclaration], namespace: cell_id::CellId) {
    let local = |ty: &mut PinType| {
        if let PinType::NamedType(id) = ty {
            *id = copied_behavior_identity(namespace, "type", *id);
        }
    };
    for declaration in types {
        declaration.id = copied_behavior_identity(namespace, "type", declaration.id);
        match &mut declaration.body {
            TypeDeclarationKind::Array { element, .. } => local(element),
            TypeDeclarationKind::Struct { fields } => {
                for field in fields {
                    field.id = copied_behavior_identity(namespace, "field", field.id);
                    local(&mut field.data_type);
                }
            }
            TypeDeclarationKind::Enum { variants } => {
                for variant in variants {
                    variant.id = copied_behavior_identity(namespace, "variant", variant.id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn fixture() -> (BlueprintDefinition, TypeId, TypeId, FieldId, VariantId) {
        let mut ids = SequenceIdGenerator::new(97_000_000);
        let mut d = BlueprintDefinition::new(ids.generate());
        let state = ids.generate();
        let variant = ids.generate();
        let array = ids.generate();
        let structure = ids.generate();
        let field = ids.generate();
        d.types = vec![
            TypeDeclaration {
                id: state,
                name: "State".into(),
                body: TypeDeclarationKind::Enum {
                    variants: vec![EnumVariantDeclaration {
                        id: variant,
                        name: "Ready".into(),
                    }],
                },
            },
            TypeDeclaration {
                id: array,
                name: "States".into(),
                body: TypeDeclarationKind::Array {
                    element_numeric: None,
                    element: PinType::NamedType(state),
                    max_items: 4,
                },
            },
            TypeDeclaration {
                id: structure,
                name: "Record".into(),
                body: TypeDeclarationKind::Struct {
                    fields: vec![StructFieldDeclaration {
                        numeric: None,
                        id: field,
                        name: "states".into(),
                        data_type: PinType::NamedType(array),
                    }],
                },
            },
        ];
        (d, structure, array, field, variant)
    }
    #[test]
    fn bounded_nominal_tables_and_literals_validate_without_any_cast_or_nested_binding() {
        let (d, structure, array, field, variant) = fixture();
        d.validate(Default::default()).unwrap();
        let state = d.types[0].id;
        let value = AuthorValue::Struct {
            ty: PinType::NamedType(structure),
            fields: [(
                field,
                AuthorValue::Array {
                    ty: PinType::NamedType(array),
                    items: vec![AuthorValue::Enum {
                        ty: PinType::NamedType(state),
                        variant,
                    }],
                },
            )]
            .into(),
        };
        d.validate_author_value(&value, PinType::NamedType(structure), Default::default())
            .unwrap();
        assert!(value.validate_type(PinType::Any).is_err());
        assert!(!PinType::Any.accepts(PinType::NamedType(structure)));
        let wrong = AuthorValue::Struct {
            ty: PinType::NamedType(structure),
            fields: BTreeMap::new(),
        };
        assert!(
            d.validate_author_value(&wrong, PinType::NamedType(structure), Default::default())
                .is_err()
        );
        let binding = AuthorValue::Array {
            ty: PinType::NamedType(array),
            items: vec![AuthorValue::Binding(
                SequenceIdGenerator::new(97_010_000).generate(),
            )],
        };
        assert!(
            d.validate_author_value(&binding, PinType::NamedType(array), Default::default())
                .is_err()
        );
        let too_many = AuthorValue::Array {
            ty: PinType::NamedType(array),
            items: (0..5)
                .map(|_| AuthorValue::Enum {
                    ty: PinType::NamedType(state),
                    variant,
                })
                .collect(),
        };
        assert_eq!(
            d.validate_author_value(&too_many, PinType::NamedType(array), Default::default()),
            Err(DefinitionError::Budget)
        );
    }
    #[test]
    fn recursive_imported_missing_and_duplicate_type_fields_reject() {
        let (mut d, structure, array, field, _) = fixture();
        d.types[1].body = TypeDeclarationKind::Array {
            element_numeric: None,
            element: PinType::NamedType(structure),
            max_items: 4,
        };
        assert!(d.validate(Default::default()).is_err());
        d.types[1].body = TypeDeclarationKind::Array {
            element_numeric: None,
            element: PinType::ImportedType {
                import: SequenceIdGenerator::new(97_020_000).generate(),
                type_id: array,
            },
            max_items: 4,
        };
        assert!(d.validate(Default::default()).is_err());
        d.types[1].body = TypeDeclarationKind::Array {
            element_numeric: None,
            element: PinType::NamedType(SequenceIdGenerator::new(97_030_000).generate()),
            max_items: 4,
        };
        assert!(d.validate(Default::default()).is_err());
        d.types[1].body = TypeDeclarationKind::Array {
            element_numeric: None,
            element: PinType::Number,
            max_items: 4,
        };
        if let TypeDeclarationKind::Struct { fields } = &mut d.types[2].body {
            fields.push(StructFieldDeclaration {
                numeric: None,
                id: field,
                name: "other".into(),
                data_type: PinType::Number,
            });
        }
        assert_eq!(
            d.validate(Default::default()),
            Err(DefinitionError::DuplicateIdentity)
        );
    }
}

impl BlueprintDefinition {
    pub fn library_type_import(
        &self,
        ty: PinType,
    ) -> Result<(&LibraryImport, TypeId), DefinitionError> {
        let (id, type_id, imports) = match ty {
            PinType::LibraryType { import, type_id } => {
                (import, type_id, self.library_imports.as_slice())
            }
            PinType::ImportedLibraryType {
                import,
                library,
                type_id,
            } => {
                let mut matches = self.imports.iter().filter(|i| i.id == import);
                let signature = &matches
                    .next()
                    .ok_or_else(|| invalid("public library type import missing"))?
                    .signature;
                if matches.next().is_some() {
                    return Err(DefinitionError::DuplicateIdentity);
                }
                (
                    library,
                    type_id,
                    signature.required_library_types.as_slice(),
                )
            }
            _ => return Err(invalid("library type reference required")),
        };
        let mut matches = imports.iter().filter(|i| i.id == id);
        let import = matches
            .next()
            .ok_or_else(|| invalid("library type context missing"))?;
        if matches.next().is_some() {
            return Err(DefinitionError::DuplicateIdentity);
        }
        if !import.library.types.iter().any(|t| t.id == type_id) {
            return Err(invalid("library type declaration missing"));
        }
        Ok((import, type_id))
    }
    /// Library aliases compare their real readonly sources, not local reference spelling or shape alone.
    pub fn pin_types_compatible(&self, target: PinType, source: PinType) -> bool {
        let library = |ty| {
            matches!(
                ty,
                PinType::LibraryType { .. } | PinType::ImportedLibraryType { .. }
            )
        };
        if library(target) || library(source) {
            let (Ok((left, lid)), Ok((right, rid))) = (
                self.library_type_import(target),
                self.library_type_import(source),
            ) else {
                return false;
            };
            return lid == rid
                && left.library.identity() == right.library.identity()
                && left
                    .source_key()
                    .ok()
                    .zip(right.source_key().ok())
                    .is_some_and(|(a, b)| a == b)
                && library_type_tables_equivalent(&left.library.types, &right.library.types);
        }
        target.accepts(source)
    }
}

/// The same declaration contract with deterministic member identity order. Labels
/// participate; array bounds and local references participate. No hashes or new authority.
pub fn library_type_tables_equivalent(left: &[TypeDeclaration], right: &[TypeDeclaration]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut unique = std::collections::BTreeSet::new();
    if left.iter().any(|d| !unique.insert(d.id)) {
        return false;
    }
    let right: std::collections::BTreeMap<_, _> = right.iter().map(|d| (d.id, d)).collect();
    if right.len() != left.len() {
        return false;
    }
    left.iter().all(|a| {
        right.get(&a.id).is_some_and(|b| {
            a.name == b.name
                && match (&a.body, &b.body) {
                    (
                        TypeDeclarationKind::Array {
                            element_numeric: na,
                            element: a,
                            max_items: ma,
                        },
                        TypeDeclarationKind::Array {
                            element_numeric: nb,
                            element: b,
                            max_items: mb,
                        },
                    ) => a == b && ma == mb && na == nb,
                    (
                        TypeDeclarationKind::Struct { fields: a },
                        TypeDeclarationKind::Struct { fields: b },
                    ) => {
                        let a: std::collections::BTreeMap<_, _> = a
                            .iter()
                            .map(|f| (f.id, (&f.name, f.data_type, &f.numeric)))
                            .collect();
                        let b: std::collections::BTreeMap<_, _> = b
                            .iter()
                            .map(|f| (f.id, (&f.name, f.data_type, &f.numeric)))
                            .collect();
                        a == b
                    }
                    (
                        TypeDeclarationKind::Enum { variants: a },
                        TypeDeclarationKind::Enum { variants: b },
                    ) => {
                        let a: std::collections::BTreeMap<_, _> =
                            a.iter().map(|v| (v.id, &v.name)).collect();
                        let b: std::collections::BTreeMap<_, _> =
                            b.iter().map(|v| (v.id, &v.name)).collect();
                        a == b
                    }
                    _ => false,
                }
        })
    })
}

/// Pure declaration-directed validation, shared by author contexts and source-less
/// SDK transport candidates. The resolver carries no runtime source or permission.
pub fn validate_author_value_with_context<'a>(
    value: &AuthorValue,
    ty: PinType,
    limits: DefinitionLimits,
    context: AuthorTypeContext<'a>,
) -> Result<(), DefinitionError> {
    validate_author_value_with_context_policy(value, ty, limits, context, false)
}
/// Borrowed canonical check for persisted library constructor literals. Reuses
/// the same declaration walker; it never clones, normalizes or grants a Source.
/// Ordinary author validation retains its existing normalization policy.
pub fn validate_normalized_author_value_with_context<'a>(
    value: &AuthorValue,
    ty: PinType,
    limits: DefinitionLimits,
    context: AuthorTypeContext<'a>,
) -> Result<(), DefinitionError> {
    validate_author_value_with_context_policy(value, ty, limits, context, true)
}
fn validate_author_value_with_context_policy<'a>(
    value: &AuthorValue,
    ty: PinType,
    limits: DefinitionLimits,
    context: AuthorTypeContext<'a>,
    canonical: bool,
) -> Result<(), DefinitionError> {
    fn walk(
        value: &AuthorValue,
        expected: PinType,
        depth: usize,
        nested: bool,
        numeric: Option<&NumericContract>,
        limits: DefinitionLimits,
        context: AuthorTypeContext<'_>,
        count: &mut usize,
        bytes: &mut usize,
        canonical: bool,
    ) -> Result<(), DefinitionError> {
        *count = count.saturating_add(1);
        if depth > MAX_TYPE_DEPTH || *count > limits.ports {
            return Err(DefinitionError::Budget);
        }
        if nested && matches!(value, AuthorValue::Binding(_)) {
            return Err(invalid("compound author literals cannot contain bindings"));
        }
        if let Some(numeric) = numeric {
            let scalar = match value {
                AuthorValue::Integer(v) => crate::function_library::ScalarValue::Integer(*v),
                AuthorValue::Number(v) => crate::function_library::ScalarValue::Number(*v),
                _ => return Err(DefinitionError::InvalidValue),
            };
            let normalized = numeric.normalize(&scalar)?;
            if canonical
                && match (&scalar, &normalized) {
                    (
                        crate::function_library::ScalarValue::Number(a),
                        crate::function_library::ScalarValue::Number(b),
                    ) => a.to_bits() != b.to_bits(),
                    _ => scalar != normalized,
                }
            {
                return Err(invalid("author numeric literal is not normalized"));
            }
        }
        match value {
            AuthorValue::Array { ty, items } => {
                if *ty != expected {
                    return Err(DefinitionError::InvalidValue);
                }
                let TypeDeclarationKind::Array {
                    element,
                    max_items,
                    element_numeric,
                } = &context.declaration(*ty)?.body
                else {
                    return Err(DefinitionError::InvalidValue);
                };
                if items.len() > *max_items as usize {
                    return Err(DefinitionError::Budget);
                }
                for item in items {
                    walk(
                        item,
                        qualify_child(*element, *ty),
                        depth + 1,
                        true,
                        element_numeric.as_ref(),
                        limits,
                        context,
                        count,
                        bytes,
                        canonical,
                    )?;
                }
            }
            AuthorValue::Struct { ty, fields } => {
                if *ty != expected {
                    return Err(DefinitionError::InvalidValue);
                }
                let TypeDeclarationKind::Struct { fields: declared } =
                    &context.declaration(*ty)?.body
                else {
                    return Err(DefinitionError::InvalidValue);
                };
                if fields.len() != declared.len() {
                    return Err(DefinitionError::InvalidValue);
                }
                for field in declared {
                    let value = fields.get(&field.id).ok_or(DefinitionError::InvalidValue)?;
                    walk(
                        value,
                        qualify_child(field.data_type, *ty),
                        depth + 1,
                        true,
                        field.numeric.as_ref(),
                        limits,
                        context,
                        count,
                        bytes,
                        canonical,
                    )?;
                }
            }
            AuthorValue::Enum { ty, variant } => {
                if *ty != expected {
                    return Err(DefinitionError::InvalidValue);
                }
                let TypeDeclarationKind::Enum { variants } = &context.declaration(*ty)?.body else {
                    return Err(DefinitionError::InvalidValue);
                };
                if !variants.iter().any(|v| v.id == *variant) {
                    return Err(DefinitionError::InvalidValue);
                }
            }
            _ => {
                value.validate_type(expected)?;
                if canonical
                    && match value {
                        AuthorValue::Number(v) => *v == 0.0 && v.is_sign_negative(),
                        AuthorValue::Color(v) => {
                            v.iter().any(|n| *n == 0.0 && n.is_sign_negative())
                        }
                        AuthorValue::Vector(v) => {
                            v.iter().any(|n| *n == 0.0 && n.is_sign_negative())
                        }
                        _ => false,
                    }
                {
                    return Err(invalid("author library literal contains negative zero"));
                }
                *bytes = bytes.saturating_add(value.text_bytes());
                if *bytes > limits.text_bytes {
                    return Err(DefinitionError::Budget);
                }
            }
        }
        Ok(())
    }
    walk(
        value, ty, 0, false, None, limits, context, &mut 0, &mut 0, canonical,
    )
}

/// Validate the whole candidate before changing any numeric member.
pub fn normalize_author_value_with_context<'a>(
    value: &mut AuthorValue,
    ty: PinType,
    limits: DefinitionLimits,
    context: AuthorTypeContext<'a>,
) -> Result<(), DefinitionError> {
    validate_author_value_with_context(value, ty, limits, context)?;
    fn walk<'a>(
        context: AuthorTypeContext<'a>,
        value: &mut AuthorValue,
        expected: PinType,
        numeric: Option<&NumericContract>,
    ) -> Result<(), DefinitionError> {
        if let Some(numeric) = numeric {
            use crate::function_library::ScalarValue as S;
            let scalar = match value {
                AuthorValue::Integer(v) => S::Integer(*v),
                AuthorValue::Number(v) => S::Number(*v),
                _ => return Err(DefinitionError::InvalidValue),
            };
            match numeric.normalize(&scalar)? {
                S::Integer(v) => *value = AuthorValue::Integer(v),
                S::Number(v) => *value = AuthorValue::Number(v),
                _ => unreachable!("numeric contract"),
            }
        }
        match value {
            AuthorValue::Array { ty, items } => {
                let TypeDeclarationKind::Array {
                    element,
                    element_numeric,
                    ..
                } = &context.declaration(expected)?.body
                else {
                    return Err(DefinitionError::InvalidValue);
                };
                for item in items {
                    walk(
                        context,
                        item,
                        qualify_child(*element, *ty),
                        element_numeric.as_ref(),
                    )?;
                }
            }
            AuthorValue::Struct { ty, fields } => {
                let TypeDeclarationKind::Struct { fields: declared } =
                    &context.declaration(expected)?.body
                else {
                    return Err(DefinitionError::InvalidValue);
                };
                for field in declared {
                    walk(
                        context,
                        fields
                            .get_mut(&field.id)
                            .ok_or(DefinitionError::InvalidValue)?,
                        qualify_child(field.data_type, *ty),
                        field.numeric.as_ref(),
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    walk(context, value, ty, None)
}

/// An immutable view of the one declaration authority. A user callback cannot
/// change the resolver between whole-value validation and normalization.
#[derive(Clone, Copy)]
pub enum AuthorTypeContext<'a> {
    Definition(&'a BlueprintDefinition),
    Library(&'a [TypeDeclaration]),
}
impl<'a> AuthorTypeContext<'a> {
    pub fn declaration(self, ty: PinType) -> Result<&'a TypeDeclaration, DefinitionError> {
        match self {
            Self::Definition(definition) => definition.type_declaration(ty),
            Self::Library(types) => {
                let PinType::NamedType(id) = ty else {
                    return Err(DefinitionError::InvalidValue);
                };
                types
                    .iter()
                    .find(|d| d.id == id)
                    .ok_or(DefinitionError::InvalidValue)
            }
        }
    }
}
