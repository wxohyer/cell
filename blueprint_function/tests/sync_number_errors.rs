use cell_blueprint_function::{sync_number::*, sync_number_errors::*, *};
fn library() -> LibrarySpec {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].inputs.truncate(1);
    library.functions[0].errors = ["z_negative", "a_other"]
        .into_iter()
        .map(|key| CallableErrorSpec {
            code: format!("{}.{}", library.id, key),
            name: key.into(),
            description: format!("Frozen {key}"),
            retryable: false,
        })
        .collect();
    library
}
fn program(library: &LibrarySpec) -> SyncNumberFallibleProgram {
    SyncNumberFallibleProgram::new(
        SyncNumberProgram::new(vec![
            SyncNumberOp::Input,
            SyncNumberOp::Constant(2.),
            SyncNumberOp::Multiply,
        ])
        .unwrap(),
        format!("{}.z_negative", library.id),
    )
    .unwrap()
}
#[test]
fn oracle_uses_actual_catalog_ascii_order_frozen_message_and_no_field() {
    let mut library = library();
    let program = program(&library);
    assert_eq!(program.business_error_index(&library, "lerp").unwrap(), 1);
    let digest = contract_digest(&library, "lerp").unwrap();
    library.functions[0].errors.reverse();
    assert_eq!(program.business_error_index(&library, "lerp").unwrap(), 1);
    assert_eq!(digest, contract_digest(&library, "lerp").unwrap());
    let error = program.evaluate(&library, "lerp", -1.).unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::Business);
    assert_eq!(error.code(), program.reject_negative_code());
    assert_eq!(error.message(), "Frozen z_negative");
    assert_eq!(error.field(), None);
    assert_eq!(program.evaluate(&library, "lerp", 3.).unwrap(), 6.);
    assert_eq!(
        program.evaluate(&library, "lerp", -0.).unwrap().to_bits(),
        0f64.to_bits()
    );
    assert!(program.evaluate(&library, "lerp", f64::NAN).is_err());
    assert!(program.business_error_index(&library, "absent").is_err());
    library.functions[0].errors.clear();
    assert!(program.evaluate(&library, "lerp", -1.).is_err());
}
#[test]
fn oracle_honors_input_and_output_contracts_before_business_or_success() {
    let mut library = library();
    let program = program(&library);
    library.functions[0].inputs[0].constraints = ScalarConstraints::Number {
        min: Some(0.),
        max: None,
    };
    assert_eq!(
        program.evaluate(&library, "lerp", -1.).unwrap_err().kind(),
        NodeErrorKind::InvalidInput
    );
    library.functions[0].outputs[0].constraints = ScalarConstraints::Number {
        min: None,
        max: Some(4.),
    };
    assert_eq!(
        program.evaluate(&library, "lerp", 3.).unwrap_err().kind(),
        NodeErrorKind::InvalidOutput
    );
    library.functions[0].call_kind = CallableKind::Task;
    assert!(program.evaluate(&library, "lerp", 1.).is_err());
}
#[cfg(feature = "macros")]
#[test]
fn actual_macro_builds_guarded_closed_ir() {
    let library = library();
    let program = cell_blueprint_function::blueprint_sync_number_try!(
        |x| x * 2. + 1.,
        reject_negative = "org.example.math.z_negative"
    )
    .unwrap();
    assert_eq!(program.evaluate(&library, "lerp", 2.).unwrap(), 5.);
    assert_eq!(
        program.evaluate(&library, "lerp", -2.).unwrap_err().kind(),
        NodeErrorKind::Business
    );
}

#[test]
fn guarded_oracle_classifies_nan_min_max_as_system_output_error() {
    let library = library();
    for operation in [SyncNumberOp::Min, SyncNumberOp::Max] {
        let program = SyncNumberFallibleProgram::new(
            SyncNumberProgram::new(vec![
                SyncNumberOp::Input,
                SyncNumberOp::Input,
                SyncNumberOp::Divide,
                SyncNumberOp::Constant(1.),
                operation,
            ])
            .unwrap(),
            format!("{}.z_negative", library.id),
        )
        .unwrap();
        assert_eq!(
            program.evaluate(&library, "lerp", 0.).unwrap_err().kind(),
            NodeErrorKind::InvalidOutput
        );
        assert_eq!(program.evaluate(&library, "lerp", 2.).unwrap(), 1.);
    }
}

#[test]
fn direct_oracle_rejects_diagnostics_exceeding_the_sdk_default_total_budget() {
    let mut library = library();
    let program = program(&library);
    let error = library.functions[0]
        .errors
        .iter_mut()
        .find(|error| error.code == program.reject_negative_code())
        .unwrap();
    error.description = "x".repeat(4096 - error.code.len());
    let admitted = program.evaluate(&library, "lerp", -1.).unwrap_err();
    assert_eq!(admitted.kind(), NodeErrorKind::Business);
    assert_eq!(admitted.code().len() + admitted.message().len(), 4096);
    library.functions[0]
        .errors
        .iter_mut()
        .find(|error| error.code == program.reject_negative_code())
        .unwrap()
        .description
        .push('x');
    assert_eq!(
        program.evaluate(&library, "lerp", -1.).unwrap_err().kind(),
        NodeErrorKind::InvalidContract
    );
}

#[test]
fn guarded_number_abi_consumes_normalized_input_before_expression() {
    let library = library();
    let program = SyncNumberFallibleProgram::new(
        SyncNumberProgram::new(vec![
            SyncNumberOp::Constant(1.),
            SyncNumberOp::Input,
            SyncNumberOp::Divide,
            SyncNumberOp::Constant(1.),
            SyncNumberOp::Min,
        ])
        .unwrap(),
        format!("{}.z_negative", library.id),
    )
    .unwrap();
    assert_eq!(program.evaluate(&library, "lerp", 0.).unwrap(), 1.);
    assert_eq!(program.evaluate(&library, "lerp", -0.).unwrap(), 1.);
}
