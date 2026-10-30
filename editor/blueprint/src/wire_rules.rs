//! Local connection rules shared by full and incremental author reducers.
use crate::{ConnectionError, NodeId, PinDefinition, PinDirection, PinType};

/// Validate only endpoint shape and primitive type acceptance, without reading a
/// graph, changing connections or allocating persistent identities. Owning
/// Definition type provenance remains an additional caller responsibility.
pub(crate) fn validate_connection_shape(
    from_node: NodeId,
    to_node: NodeId,
    source: &PinDefinition,
    target: &PinDefinition,
) -> Result<PinType, ConnectionError> {
    if from_node == to_node {
        return Err(ConnectionError::SameNode);
    }
    if source.direction != PinDirection::Output || target.direction != PinDirection::Input {
        return Err(ConnectionError::DirectionMismatch);
    }
    if !target.data_type.accepts(source.data_type) {
        return Err(ConnectionError::TypeMismatch {
            from: source.data_type,
            to: target.data_type,
        });
    }
    Ok(source.data_type)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn validate(source: PinType, target: PinType) -> Result<PinType, ConnectionError> {
        let mut ids = SequenceIdGenerator::new(300_000);
        validate_connection_shape(
            ids.generate(),
            ids.generate(),
            &PinDefinition::new("out", "", source, PinDirection::Output),
            &PinDefinition::new("in", "", target, PinDirection::Input),
        )
    }

    #[test]
    fn primitive_conversion_is_directional_and_returns_source_type() {
        assert_eq!(
            validate(PinType::Number, PinType::String),
            Ok(PinType::Number)
        );
        assert_eq!(
            validate(PinType::String, PinType::Number),
            Err(ConnectionError::TypeMismatch {
                from: PinType::String,
                to: PinType::Number
            })
        );
        assert_eq!(validate(PinType::Flow, PinType::Flow), Ok(PinType::Flow));
        assert_eq!(validate(PinType::Bytes, PinType::Bytes), Ok(PinType::Bytes));
        for opaque in [PinType::Flow, PinType::Bytes] {
            assert!(validate(opaque, PinType::Any).is_err());
            assert!(validate(PinType::Any, opaque).is_err());
        }
    }

    #[test]
    fn library_aliases_still_require_exact_local_acceptance() {
        let mut ids = SequenceIdGenerator::new(310_000);
        let import = ids.generate();
        let type_id = ids.generate();
        let source = PinType::LibraryType { import, type_id };
        let alias = PinType::LibraryType {
            import: ids.generate(),
            type_id,
        };
        assert_eq!(validate(source, source), Ok(source));
        assert_eq!(
            validate(source, alias),
            Err(ConnectionError::TypeMismatch {
                from: source,
                to: alias
            })
        );
        assert!(validate(source, PinType::Any).is_err());
        assert!(validate(PinType::Any, source).is_err());
        let public = ids.generate();
        let imported = PinType::ImportedLibraryType {
            import: public,
            library: import,
            type_id,
        };
        assert_eq!(validate(imported, imported), Ok(imported));
        assert!(validate(source, imported).is_err());
        let foreign_public = PinType::ImportedLibraryType {
            import: ids.generate(),
            library: import,
            type_id,
        };
        assert!(validate(imported, foreign_public).is_err());
    }

    #[test]
    fn self_node_precedes_direction_and_direction_precedes_type() {
        let mut ids = SequenceIdGenerator::new(320_000);
        let source = ids.generate();
        let target = ids.generate();
        let wrong_source = PinDefinition::new("out", "", PinType::Number, PinDirection::Input);
        let wrong_target = PinDefinition::new("in", "", PinType::Boolean, PinDirection::Output);
        assert_eq!(
            validate_connection_shape(source, source, &wrong_source, &wrong_target),
            Err(ConnectionError::SameNode)
        );
        assert_eq!(
            validate_connection_shape(source, target, &wrong_source, &wrong_target),
            Err(ConnectionError::DirectionMismatch)
        );
        // The full model must preserve its earlier SameNode result even when
        // endpoint lookup would fail before reaching this local helper.
        let mut editor = crate::BlueprintEditor::new();
        assert_eq!(
            editor.connect(source, usize::MAX, source, usize::MAX),
            Err(ConnectionError::SameNode)
        );
    }
}
