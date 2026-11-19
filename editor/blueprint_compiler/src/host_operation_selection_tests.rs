//! Operation-only author signatures equal the original full selection. Runtime
//! publication/implementation provenance still belongs to the frozen compiler context.
use super::*;
use blueprint::{
    HostOperation, HostOperationSpec, HostParameter, LibraryTypePublication, LibraryTypeSource,
    TypeKey, TypeSource, ValueType,
};
use blueprint_definition::function_library::{FUNCTION_LIBRARY_SCHEMA_ID, LibrarySpec};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
fn spec(operation: HostOperation, ty: ValueType) -> HostOperationSpec {
    HostOperationSpec {
        operation,
        version: 1,
        kind: operation.kind(),
        inputs: vec![],
        outputs: vec![HostParameter {
            name: "result".into(),
            ty,
            object_kind: None,
        }],
    }
}
fn scalar_fixture() -> (BlueprintDefinition, Vec<HostOperationSpec>) {
    let mut ids = SequenceIdGenerator::new(0x3dc90d);
    (
        BlueprintDefinition::new(ids.generate()),
        vec![
            spec(HostOperation::UiGetValue, ValueType::Float),
            spec(HostOperation::UiGetText, ValueType::Str),
        ],
    )
}
#[test]
fn selected_scalar_operation_matches_its_full_catalog_item_and_ignores_unrelated_graphs() {
    let (definition, catalog) = scalar_fixture();
    let full = program_compiler::host_signatures_for_definition(&definition, &catalog).unwrap();
    for operation in [HostOperation::UiGetText, HostOperation::UiGetValue] {
        let selected =
            program_compiler::host_signature_for_operation(&definition, operation, &catalog)
                .unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(
            &selected[0],
            full.iter().find(|s| s.operation == operation).unwrap()
        );
    }
    // The full selector inspects an unrelated graph's nominal operation. A
    // one-operation selector must not inherit that graph traversal/rejection.
    let mut definition = definition;
    let mut catalog = catalog;
    let mut ids = SequenceIdGenerator::new(0x3dc90f);
    catalog[1].outputs[0].ty = ValueType::Typed(TypeKey {
        source: TypeSource::Definition(blueprint::DefinitionSourceKey {
            definition: definition.id,
            resource: blueprint::FrozenResourceRef {
                project: ids.next_raw(),
                resource: ids.next_raw(),
                kind: blueprint::ResourceKind::Blueprint,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: [9; 32],
                },
            },
        }),
        id: ids.generate(),
    });
    let mut unrelated = NodeData::new(ids.generate(), NodeTemplate::HostQuery);
    unrelated.property = NodeProperty::HostCall(HostCallProperty {
        operation: Some(HostOperation::UiGetText),
        version: 1,
    });
    definition.graphs.push(GraphDefinition {
        id: ids.generate(),
        name: "Unrelated graph".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![unrelated],
            ..Default::default()
        },
    });
    assert!(program_compiler::host_signatures_for_definition(&definition, &catalog).is_err());
    let selected = program_compiler::host_signature_for_operation(
        &definition,
        HostOperation::UiGetValue,
        &catalog,
    )
    .unwrap();
    assert_eq!(
        &selected[0],
        full.iter()
            .find(|s| s.operation == HostOperation::UiGetValue)
            .unwrap()
    );
}
fn nominal_type(
    library: &LibrarySpec,
    id: blueprint_definition::TypeId,
    package: blueprint_definition::LibraryPackageSource,
    digest: String,
) -> ValueType {
    let source = LibraryTypeSource::new(
        library.identity(),
        "1".into(),
        digest,
        LibraryTypePublication::Wasm {
            package_digest: format!("sha256:{}", "a".repeat(64)),
        },
        Some(package),
    )
    .unwrap();
    ValueType::Typed(TypeKey {
        source: TypeSource::Library(source),
        id,
    })
}
#[test]
fn selected_nominal_operation_matches_full_and_rejects_wrong_digest_locator_identity_and_type() {
    let mut ids = SequenceIdGenerator::new(0x3dc90e);
    let id = ids.generate();
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.selected_host".into(),
        namespace: ids.next_raw(),
        version: "1.0.0".into(),
        name: "Selected Host".into(),
        description: String::new(),
        functions: vec![],
        types: vec![TypeDeclaration {
            id,
            name: "BoundedNumbers".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::Number,
                max_items: 8,
                element_numeric: None,
            },
        }],
    };
    library.validate(Default::default()).unwrap();
    let digest = cell_blueprint_function::library_type_contract_digest(&library).unwrap();
    let package = blueprint_definition::LibraryPackageSource {
        project: ids.next_raw(),
        asset: ids.next_raw(),
        revision: ids.next_raw(),
    };
    let mut definition = BlueprintDefinition::new(ids.generate());
    let import = ids.generate();
    definition.library_imports.push(LibraryImport {
        reference_owner: None,
        id: import,
        library: library.clone(),
        callables: vec![],
        package_source: Some(package),
    });
    let nominal = nominal_type(&library, id, package, digest.clone());
    let mut catalog = vec![
        spec(HostOperation::UiGetValue, ValueType::Float),
        spec(HostOperation::UiGetText, nominal),
    ];
    let full = program_compiler::host_signatures_for_definition(&definition, &catalog).unwrap();
    let selected = program_compiler::host_signature_for_operation(
        &definition,
        HostOperation::UiGetText,
        &catalog,
    )
    .unwrap();
    assert_eq!(
        selected[0],
        *full
            .iter()
            .find(|s| s.operation == HostOperation::UiGetText)
            .unwrap()
    );
    assert_eq!(
        selected[0].outputs[0].data_type,
        PinType::LibraryType {
            import,
            type_id: id
        }
    );
    for case in 0..4 {
        let mut source_library = library.clone();
        let mut source_package = package;
        let mut source_digest = digest.clone();
        let mut source_id = id;
        match case {
            0 => {
                source_digest = format!("sha256:{}", "0".repeat(64));
                assert_ne!(source_digest, digest);
            }
            1 => source_package.revision = ids.next_raw(),
            2 => source_library.namespace = ids.next_raw(),
            _ => source_id = ids.generate(),
        }
        catalog[1].outputs[0].ty =
            nominal_type(&source_library, source_id, source_package, source_digest);
        assert!(
            program_compiler::host_signature_for_operation(
                &definition,
                HostOperation::UiGetText,
                &catalog
            )
            .is_err(),
            "case {case}"
        );
    }
}
#[test]
fn selected_operation_requires_current_unambiguous_complete_catalog_and_valid_ports() {
    let (definition, catalog) = scalar_fixture();
    assert!(
        program_compiler::host_signature_for_operation(
            &definition,
            HostOperation::UiClose,
            &catalog
        )
        .is_err()
    );
    for case in 0..4 {
        let mut bad = catalog.clone();
        match case {
            0 => bad.push(bad[0].clone()),
            1 => bad[1].version = 0,
            2 => bad[1].kind = HostOperation::UiCreate.kind(),
            _ => {
                let duplicate = bad[1].outputs[0].clone();
                bad[1].outputs.push(duplicate);
            }
        }
        assert!(
            program_compiler::host_signature_for_operation(
                &definition,
                HostOperation::UiGetValue,
                &bad
            )
            .is_err(),
            "even invalid nonselected catalog entries must reject: {case}"
        );
    }
}
