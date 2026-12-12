//! Standalone Blueprint templates use ordinary local structures. This only runs at
//! document creation. Loading an existing definition must never change its schema.

use crate::{
    AuthorValue, BlueprintDefinition, DefinitionId, PinType, StructFieldDeclaration,
    TypeDeclaration, TypeDeclarationKind,
};
use cell_id::NamespacedIdGenerator;

const VECTOR2: &[&str] = &["X", "Y"];
const QUATERNION: &[&str] = &["X", "Y", "Z", "W"];
const MATRIX: &[&str] = &[
    "M11", "M21", "M31", "M41", "M12", "M22", "M32", "M42", "M13", "M23", "M33", "M43", "M14",
    "M24", "M34", "M44",
];

fn declaration(owner: DefinitionId, name: &str, components: &[&str]) -> TypeDeclaration {
    let ids = NamespacedIdGenerator::new(owner.into_raw());
    let id = ids.derive::<crate::TypeId>(format!("math/{name}"));
    let fields = NamespacedIdGenerator::new(id.into_raw());
    TypeDeclaration {
        id,
        name: name.into(),
        body: TypeDeclarationKind::Struct {
            fields: components
                .iter()
                .map(|component| StructFieldDeclaration {
                    id: fields.derive(component),
                    name: (*component).into(),
                    data_type: PinType::Number,
                    numeric: None,
                })
                .collect(),
        },
    }
}

pub(crate) fn initial_types(owner: DefinitionId) -> Vec<TypeDeclaration> {
    [
        ("Vector2", VECTOR2),
        ("Quaternion", QUATERNION),
        ("Matrix4x4", MATRIX),
    ]
    .into_iter()
    .map(|(name, components)| declaration(owner, name, components))
    .collect()
}

/// Only assign an identity rotation/matrix to an exact template declaration.
/// A user-defined structure with the same display name retains its own defaults.
pub fn initial_math_value(definition: &BlueprintDefinition, ty: PinType) -> Option<AuthorValue> {
    let PinType::NamedType(id) = ty else {
        return None;
    };
    let actual = definition.types.iter().find(|row| row.id == id)?;
    let components = match actual.name.as_str() {
        "Quaternion" => QUATERNION,
        "Matrix4x4" => MATRIX,
        _ => return None,
    };
    if *actual != declaration(definition.id, &actual.name, components) {
        return None;
    }
    let TypeDeclarationKind::Struct { fields } = &actual.body else {
        return None;
    };
    Some(AuthorValue::Struct {
        ty,
        fields: fields
            .iter()
            .map(|field| {
                let one = matches!(field.name.as_str(), "W" | "M11" | "M22" | "M33" | "M44");
                (field.id, AuthorValue::Number(if one { 1. } else { 0. }))
            })
            .collect(),
    })
}
