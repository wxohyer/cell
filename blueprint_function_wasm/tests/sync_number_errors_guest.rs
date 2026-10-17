use cell_blueprint_function::{sync_number::*, sync_number_errors::*, *};
use cell_blueprint_function_wasm::{sync_guest, *};
use wasmparser::{Operator, Parser, Payload};
fn fixture() -> (ModuleSection, SyncNumberFallibleProgram) {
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
    let program = SyncNumberFallibleProgram::new(
        SyncNumberProgram::new(vec![SyncNumberOp::Input]).unwrap(),
        format!("{}.z_negative", library.id),
    )
    .unwrap();
    let digest = contract_digest(&library, "lerp").unwrap();
    (
        ModuleSection {
            schema_version: 1,
            abi_version: 1,
            profile: SYNC_NUMBER_ERRORS_WASM_PROFILE.into(),
            library,
            entries: vec![ModuleEntry {
                function_id: "lerp".into(),
                contract_version: "1.0.0".into(),
                contract_digest: digest,
                entry_key: 0,
            }],
        },
        program,
    )
}
#[test]
fn generated_real_guest_has_only_indexed_failure_import_and_offset_run_export() {
    let (section, program) = fixture();
    let module = sync_guest::generate_fallible(&section, &program).unwrap();
    let mut imports = Vec::new();
    let mut operators = Vec::new();
    let mut run = None;
    for payload in Parser::new(0).parse_all(module.bytes()) {
        match payload.unwrap() {
            Payload::ImportSection(reader) => {
                for import in reader.into_imports() {
                    let import = import.unwrap();
                    imports.push((import.module.to_owned(), import.name.to_owned()));
                }
            }
            Payload::ExportSection(reader) => {
                for export in reader {
                    let export = export.unwrap();
                    if export.name == "run" {
                        run = Some(export.index);
                    }
                }
            }
            Payload::CodeSectionEntry(body) => {
                for operator in body.get_operators_reader().unwrap() {
                    operators.push(operator.unwrap());
                }
            }
            _ => {}
        }
    }
    assert_eq!(
        imports,
        [("cell_sync_business".to_owned(), "fail".to_owned())]
    );
    assert_eq!(run, Some(1));
    assert!(matches!(
        operators[0],
        Operator::LocalGet { local_index: 0 }
    ));
    assert!(matches!(operators[2], Operator::F64Lt));
    assert!(matches!(operators[4], Operator::I32Const { value: 1 }));
    assert!(matches!(operators[5], Operator::Call { function_index: 0 }));
    let mut reordered = section.clone();
    reordered.library.functions[0].errors.reverse();
    assert!(sync_guest::generate_fallible(&reordered, &program).is_ok());
}
#[test]
fn generator_rejects_wrong_profile_entry_and_absent_declared_code() {
    let (mut section, program) = fixture();
    section.entries[0].entry_key = 1;
    assert!(sync_guest::generate_fallible(&section, &program).is_err());
    section.entries[0].entry_key = 0;
    section.profile = SYNC_NUMBER_WASM_PROFILE.into();
    assert!(sync_guest::generate_fallible(&section, &program).is_err());
    let (section, _) = fixture();
    let wrong = SyncNumberFallibleProgram::new(
        SyncNumberProgram::new(vec![SyncNumberOp::Input]).unwrap(),
        "org.example.math.absent",
    )
    .unwrap();
    assert!(sync_guest::generate_fallible(&section, &wrong).is_err());
}

#[test]
fn nan_min_max_vectors_generate_real_modules_for_both_sync_profiles() {
    let (section, _) = fixture();
    for (operation, min) in [(SyncNumberOp::Min, true), (SyncNumberOp::Max, false)] {
        for nan_first in [false, true] {
            let mut operations = vec![
                SyncNumberOp::Input,
                SyncNumberOp::Input,
                SyncNumberOp::Divide,
            ];
            if nan_first {
                operations.push(SyncNumberOp::Constant(1.));
            } else {
                operations.insert(0, SyncNumberOp::Constant(1.));
            }
            operations.push(operation);
            let program = SyncNumberProgram::new(operations).unwrap();
            assert_eq!(
                program.evaluate(0.).unwrap_err().kind(),
                NodeErrorKind::InvalidInput
            );
            assert_eq!(program.evaluate(2.).unwrap(), 1.);
            let guarded =
                SyncNumberFallibleProgram::new(program.clone(), "org.example.math.z_negative")
                    .unwrap();
            let fallible = sync_guest::generate_fallible(&section, &guarded).unwrap();
            let mut ordinary_section = section.clone();
            ordinary_section.profile = SYNC_NUMBER_WASM_PROFILE.into();
            ordinary_section.library.functions[0].errors.clear();
            ordinary_section.entries[0].contract_digest =
                contract_digest(&ordinary_section.library, "lerp").unwrap();
            let ordinary = sync_guest::generate(&ordinary_section, &program).unwrap();
            for module in [ordinary, fallible] {
                let mut division = 0;
                let mut minimum = 0;
                let mut maximum = 0;
                for payload in Parser::new(0).parse_all(module.bytes()) {
                    if let Payload::CodeSectionEntry(body) = payload.unwrap() {
                        for operator in body.get_operators_reader().unwrap() {
                            match operator.unwrap() {
                                Operator::F64Div => division += 1,
                                Operator::F64Min => minimum += 1,
                                Operator::F64Max => maximum += 1,
                                _ => {}
                            }
                        }
                    }
                }
                assert_eq!(division, 1);
                assert_eq!(minimum, if min { 1 } else { 0 });
                assert_eq!(maximum, if min { 0 } else { 1 });
            }
        }
    }
}

#[test]
fn input_zero_normalization_vector_uses_the_same_guest_for_both_zero_signs() {
    let (section, _) = fixture();
    let program = SyncNumberProgram::new(vec![
        SyncNumberOp::Constant(1.),
        SyncNumberOp::Input,
        SyncNumberOp::Divide,
        SyncNumberOp::Constant(1.),
        SyncNumberOp::Min,
    ])
    .unwrap();
    let guarded =
        SyncNumberFallibleProgram::new(program.clone(), "org.example.math.z_negative").unwrap();
    for input in [0.0, -0.0] {
        assert_eq!(program.evaluate(input).unwrap(), 1.);
        assert_eq!(
            guarded.evaluate(&section.library, "lerp", input).unwrap(),
            1.
        );
    }
    let fallible = sync_guest::generate_fallible(&section, &guarded).unwrap();
    let mut ordinary_section = section.clone();
    ordinary_section.profile = SYNC_NUMBER_WASM_PROFILE.into();
    ordinary_section.library.functions[0].errors.clear();
    ordinary_section.entries[0].contract_digest =
        contract_digest(&ordinary_section.library, "lerp").unwrap();
    let ordinary = sync_guest::generate(&ordinary_section, &program).unwrap();
    for module in [ordinary, fallible] {
        let mut sequence = Vec::new();
        for payload in Parser::new(0).parse_all(module.bytes()) {
            if let Payload::CodeSectionEntry(body) = payload.unwrap() {
                for operator in body.get_operators_reader().unwrap() {
                    match operator.unwrap() {
                        Operator::F64Const { value } if f64::from_bits(value.bits()) == 1.0 => {
                            sequence.push("one")
                        }
                        Operator::LocalGet { local_index: 0 } => sequence.push("input"),
                        Operator::F64Div => sequence.push("divide"),
                        Operator::F64Min => sequence.push("min"),
                        _ => {}
                    }
                }
            }
        }
        assert!(sequence.ends_with(&["one", "input", "divide", "one", "min"]));
    }
}
