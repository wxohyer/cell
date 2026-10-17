mod common;
use cell_blueprint_function::{ScalarConstraints, ScalarType, contract_digest};
use cell_blueprint_function_wasm::{ModuleErrorKind, ModuleSection, ValidatedModule};
use std::sync::Arc;

#[test]
fn scalar_profile_refuses_valid_bytes_descriptor_even_with_forged_matching_jcs_digest() {
    let mut section = common::section();
    let function = &mut section.library.functions[0];
    function.inputs.truncate(1);
    function.inputs[0].value_type = ScalarType::Bytes;
    function.inputs[0].default = None;
    function.inputs[0].constraints = ScalarConstraints::Bytes {
        max_bytes: 8 * 1024 * 1024,
    };
    function.outputs[0].value_type = ScalarType::Bytes;
    function.outputs[0].constraints = ScalarConstraints::None;
    section.library.validate(Default::default()).unwrap();
    // A malicious publisher can compute a correct digest and canonical JSON;
    // the scalar profile must still reject the unsupported runtime-only field.
    section.entries[0].contract_digest = contract_digest(&section.library, "lerp").unwrap();
    let forged_jcs = serde_json_canonicalizer::to_vec(&section).unwrap();
    let error = ModuleSection::decode(&forged_jcs).unwrap_err();
    assert_eq!(error.kind, ModuleErrorKind::Contract);
    assert!(error.message.contains("unsupported by cell.scalar.v1"));
    let module = common::module(common::Options {
        section_bytes: Some(forged_jcs),
        ..Default::default()
    });
    assert_eq!(
        ValidatedModule::validate(Arc::from(module.clone()))
            .unwrap_err()
            .kind,
        ModuleErrorKind::Contract
    );
    assert!(cell_blueprint_function_wasm::pack::seal_module(&module).is_err());
}
