use crate::*;
use blueprint_definition::TypeDeclarationKind;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn normalized_library_default(
    library: &LibrarySpec,
    ty: ScalarType,
    constraints: &ScalarConstraints,
    value: &blueprint_definition::AuthorValue,
) -> NodeResult<blueprint_definition::AuthorValue> {
    use blueprint_definition::function_library::{
        library_field_pin_type, normalize_library_author_field, validate_library_author_field,
    };
    let expected =
        library_field_pin_type(ty).map_err(|e| NodeError::invalid_contract(e.to_string()))?;
    let context = blueprint_definition::AuthorTypeContext::Library(&library.types);
    validate_library_author_field(
        value,
        expected,
        ty,
        constraints,
        context,
        Default::default(),
    )
    .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
    let mut value = value.clone();
    normalize_library_author_field(
        &mut value,
        expected,
        ty,
        constraints,
        context,
        Default::default(),
    )
    .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
    Ok(value)
}

/// Canonical bytes are the contract projection only. Hashing adds the fixed
/// `cell.callable-contract.v1\0` domain prefix.
pub fn canonical_contract_bytes(library: &LibrarySpec, function_id: &str) -> NodeResult<Vec<u8>> {
    library
        .validate(Default::default())
        .map_err(|error| NodeError::invalid_contract(error.to_string()))?;
    let function = library
        .functions
        .iter()
        .find(|function| function.id == function_id)
        .ok_or_else(|| NodeError::invalid_contract("function is absent from library"))?;
    let fields = |fields: Vec<(
        &str,
        ScalarType,
        Option<&blueprint_definition::AuthorValue>,
        &ScalarConstraints,
    )>|
     -> NodeResult<Vec<Value>> {
        let mut fields = fields;
        fields.sort_by_key(|field| field.0);
        fields
            .into_iter()
            .map(|(key, value_type, default, constraints)| {
                let mut value =
                    json!({"key":key,"value_type":value_type,"constraints":constraints});
                if let Some(default) = default {
                    value["default"] = serde_json::to_value(
                        blueprint_definition::function_library::author_value_codec::Borrowed(
                            &normalized_library_default(library, value_type, constraints, default)?,
                        ),
                    )
                    .map_err(|error| NodeError::invalid_contract(error.to_string()))?;
                }
                Ok(value)
            })
            .collect()
    };
    let inputs = fields(
        function
            .inputs
            .iter()
            .map(|field| {
                (
                    field.key.as_str(),
                    field.value_type,
                    field.default.as_ref(),
                    &field.constraints,
                )
            })
            .collect(),
    )?;
    let parameters = fields(
        function
            .parameters
            .iter()
            .map(|field| {
                (
                    field.key.as_str(),
                    field.value_type,
                    field.default.as_ref(),
                    &field.constraints,
                )
            })
            .collect(),
    )?;
    let outputs = fields(
        function
            .outputs
            .iter()
            .map(|field| {
                (
                    field.key.as_str(),
                    field.value_type,
                    field.default.as_ref(),
                    &field.constraints,
                )
            })
            .collect(),
    )?;
    let mut capabilities = function.capabilities.clone();
    capabilities.sort();
    let mut errors: Vec<_> = function.errors.iter().collect();
    errors.sort_by_key(|error| &error.code);
    let errors: Vec<_> = errors
        .into_iter()
        .map(|error| json!({"code":error.code,"retryable":error.retryable}))
        .collect();
    let mut projection = json!({
        "schema_id": library.schema_id,
        "schema_version": library.schema_version, "library": library.identity(),
        "function": { "id":function.id,"version":function.version,"effect":function.effect,
            "call_kind":function.call_kind,"determinism":function.determinism,"query_epoch":function.query_epoch,
            "state_model":function.state_model,"inputs":inputs,"parameters":parameters,"outputs":outputs,
            "capabilities":capabilities,"errors":errors }
    });
    if let Some(context) = function.host_context {
        projection["function"]["host_context"] = serde_json::to_value(context)
            .map_err(|error| NodeError::invalid_contract(error.to_string()))?;
    }
    // Primitive callable contracts keep their exact v1 projection. Named
    // fields additionally freeze the whole validated library type closure,
    // including declarations not reachable from this particular function.
    if function
        .inputs
        .iter()
        .chain(&function.outputs)
        .map(|field| field.value_type)
        .chain(function.parameters.iter().map(|field| field.value_type))
        .any(|ty| matches!(ty, ScalarType::Named(_)))
    {
        projection["function"]["library_type_contract_digest"] =
            json!(library_type_contract_digest_validated(library)?);
    }
    serde_json_canonicalizer::to_vec(&projection)
        .map_err(|error| NodeError::invalid_contract(error.to_string()))
}

/// Canonical type declarations from the descriptor's single validated closure.
/// Library identity and publication provenance are carried separately by the
/// exact library type source. Member names are runtime contract metadata.
pub fn canonical_library_type_contract_bytes(library: &LibrarySpec) -> NodeResult<Vec<u8>> {
    library
        .validate(Default::default())
        .map_err(|error| NodeError::invalid_contract(error.to_string()))?;
    canonical_library_type_contract_bytes_validated(library)
}

fn canonical_library_type_contract_bytes_validated(library: &LibrarySpec) -> NodeResult<Vec<u8>> {
    let mut declarations = library.types.clone();
    declarations.sort_by_key(|declaration| declaration.id);
    for declaration in &mut declarations {
        match &mut declaration.body {
            TypeDeclarationKind::Array { .. } => {}
            TypeDeclarationKind::Struct { fields } => fields.sort_by_key(|field| field.id),
            TypeDeclarationKind::Enum { variants } => variants.sort_by_key(|variant| variant.id),
        }
    }
    serde_json_canonicalizer::to_vec(&json!({"version":"1", "types":declarations}))
        .map_err(|error| NodeError::invalid_contract(error.to_string()))
}

/// SHA-256 of the canonical type closure with its distinct v1 domain.
pub fn library_type_contract_digest(library: &LibrarySpec) -> NodeResult<String> {
    library
        .validate(Default::default())
        .map_err(|error| NodeError::invalid_contract(error.to_string()))?;
    library_type_contract_digest_validated(library)
}

fn library_type_contract_digest_validated(library: &LibrarySpec) -> NodeResult<String> {
    let bytes = canonical_library_type_contract_bytes_validated(library)?;
    let mut hash = Sha256::new();
    hash.update(b"cell.library-type-contract.v1\0");
    hash.update(bytes);
    Ok(format!("sha256:{:x}", hash.finalize()))
}

pub fn contract_digest(library: &LibrarySpec, function_id: &str) -> NodeResult<String> {
    let bytes = canonical_contract_bytes(library, function_id)?;
    let mut hash = Sha256::new();
    hash.update(b"cell.callable-contract.v1\0");
    hash.update(bytes);
    Ok(format!("sha256:{:x}", hash.finalize()))
}
