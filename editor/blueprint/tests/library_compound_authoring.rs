#[path = "support/format_environment.rs"]
mod format_environment;
use blueprint_definition::{function_library::*, *};
use std::collections::BTreeMap;
fn namespace() -> cell_id::CellId {
    "8e5b814c-0e90-47a2-ae2a-d0f4c40564c2".parse().unwrap()
}
fn tid(key: &str) -> TypeId {
    derive_type_id(namespace(), key).unwrap()
}
fn fid(key: &str) -> FieldId {
    derive_type_field_id(namespace(), "record", key).unwrap()
}
fn variant(key: &str) -> VariantId {
    derive_type_variant_id(namespace(), "state", key).unwrap()
}
fn number32() -> Option<NumericContract> {
    Some(NumericContract {
        value_type: ScalarType::Number32,
        constraints: ScalarConstraints::Number {
            min: Some(-1.),
            max: Some(2.),
        },
    })
}
fn declarations() -> Vec<TypeDeclaration> {
    let member = |key: &str, data_type, numeric| StructFieldDeclaration {
        id: fid(key),
        name: key.into(),
        data_type,
        numeric,
    };
    vec![
        TypeDeclaration {
            id: tid("state"),
            name: "State".into(),
            body: TypeDeclarationKind::Enum {
                variants: vec![
                    EnumVariantDeclaration {
                        id: variant("ready"),
                        name: "Ready".into(),
                    },
                    EnumVariantDeclaration {
                        id: variant("done"),
                        name: "Done".into(),
                    },
                ],
            },
        },
        TypeDeclaration {
            id: tid("integers"),
            name: "Integers".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::Integer,
                element_numeric: None,
                max_items: 4,
            },
        },
        TypeDeclaration {
            id: tid("options"),
            name: "Options".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::Number,
                element_numeric: number32(),
                max_items: 4,
            },
        },
        TypeDeclaration {
            id: tid("record"),
            name: "Record".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    member("minimum", PinType::Integer, None),
                    member("maximum", PinType::Integer, None),
                    member("gain", PinType::Number, number32()),
                    member("color", PinType::Color, None),
                    member("vector", PinType::Vector, None),
                    member("text", PinType::Text, None),
                    member("name", PinType::Name, None),
                    member("state", PinType::NamedType(tid("state")), None),
                    member("counts", PinType::NamedType(tid("integers")), None),
                ],
            },
        },
        TypeDeclaration {
            id: tid("rows"),
            name: "Rows".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::NamedType(tid("record")),
                element_numeric: None,
                max_items: 4,
            },
        },
    ]
}
fn record() -> AuthorValue {
    AuthorValue::Struct {
        ty: PinType::NamedType(tid("record")),
        fields: BTreeMap::from([
            (fid("minimum"), AuthorValue::Integer(i64::MIN)),
            (fid("maximum"), AuthorValue::Integer(i64::MAX)),
            (fid("gain"), AuthorValue::Number(0.1)),
            (fid("color"), AuthorValue::Color([-0., 0.1, 1., 1.])),
            (fid("vector"), AuthorValue::Vector([-0., 0.1, 1.])),
            (fid("text"), AuthorValue::Text("汉字🦀\n".into())),
            (fid("name"), AuthorValue::Name("样本".into())),
            (
                fid("state"),
                AuthorValue::Enum {
                    ty: PinType::NamedType(tid("state")),
                    variant: variant("done"),
                },
            ),
            (
                fid("counts"),
                AuthorValue::Array {
                    ty: PinType::NamedType(tid("integers")),
                    items: vec![
                        AuthorValue::Integer(9_007_199_254_740_993),
                        AuthorValue::Integer(-9_007_199_254_740_993),
                    ],
                },
            ),
        ]),
    }
}
fn rows() -> AuthorValue {
    AuthorValue::Array {
        ty: PinType::NamedType(tid("rows")),
        items: vec![record()],
    }
}
fn options() -> AuthorValue {
    AuthorValue::Array {
        ty: PinType::NamedType(tid("options")),
        items: vec![AuthorValue::Number(0.1), AuthorValue::Number(-0.)],
    }
}
fn port(key: &str, value_type: ScalarType, default: Option<AuthorValue>) -> CallablePortSpec {
    CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type,
        default,
        constraints: ScalarConstraints::None,
    }
}
fn parameter(
    key: &str,
    value_type: ScalarType,
    default: Option<AuthorValue>,
) -> CallableParameterSpec {
    CallableParameterSpec {
        key: key.into(),
        name: key.into(),
        value_type,
        default,
        constraints: ScalarConstraints::None,
    }
}
fn library() -> LibrarySpec {
    let mut lib: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    lib.id = "test.author".into();
    lib.types = declarations();
    let f = &mut lib.functions[0];
    f.id = "probe".into();
    f.inputs = vec![port("rows", ScalarType::Named(tid("rows")), Some(rows()))];
    f.parameters = vec![
        parameter(
            "options",
            ScalarType::Named(tid("options")),
            Some(options()),
        ),
        parameter("choose", ScalarType::Integer, Some(AuthorValue::Integer(7))),
    ];
    f.outputs = vec![port("result", ScalarType::Integer, None)];
    f.errors = vec![CallableErrorSpec {
        code: "test.author.range".into(),
        name: "Range".into(),
        description: "business failure".into(),
        retryable: false,
    }];
    lib
}
fn normalize(
    lib: &LibrarySpec,
    value: &mut AuthorValue,
    type_key: &str,
    limits: LibraryAuthorValueLimits,
) -> Result<LibraryAuthorValueCost, LibraryValidationError> {
    normalize_library_author_field(
        value,
        PinType::NamedType(tid(type_key)),
        ScalarType::Named(tid(type_key)),
        &ScalarConstraints::None,
        AuthorTypeContext::Library(&lib.types),
        limits,
    )
}

fn qualify(value: &mut AuthorValue, import: LibraryImportId) {
    match value {
        AuthorValue::Array { ty, items } => {
            if let PinType::NamedType(type_id) = *ty {
                *ty = PinType::LibraryType { import, type_id };
            }
            for v in items {
                qualify(v, import);
            }
        }
        AuthorValue::Struct { ty, fields } => {
            if let PinType::NamedType(type_id) = *ty {
                *ty = PinType::LibraryType { import, type_id };
            }
            for v in fields.values_mut() {
                qualify(v, import);
            }
        }
        AuthorValue::Enum { ty, .. } => {
            if let PinType::NamedType(type_id) = *ty {
                *ty = PinType::LibraryType { import, type_id };
            }
        }
        _ => {}
    }
}
fn owned_rows(import: LibraryImportId, gain: f64) -> AuthorValue {
    let mut value = rows();
    qualify(&mut value, import);
    let AuthorValue::Array { items, .. } = &mut value else {
        panic!()
    };
    let AuthorValue::Struct { fields, .. } = &mut items[0] else {
        panic!()
    };
    fields.insert(fid("gain"), AuthorValue::Number(gain));
    value
}
fn owned_options(import: LibraryImportId) -> AuthorValue {
    let mut value = options();
    qualify(&mut value, import);
    value
}

use blueprint_editor::function_library::{self, LibraryCatalogEntry};
use blueprint_editor::{author_commands::*, program_compiler::*, *};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use cell_semantics::*;
use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
fn entry(only: bool) -> LibraryCatalogEntry {
    let mut lib = library();
    if only {
        lib.functions[0].inputs = vec![port(
            "flag",
            ScalarType::Boolean,
            Some(AuthorValue::Boolean(true)),
        )];
    }
    lib.validate(Default::default()).unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: lib.identity(),
            function_id: "probe".into(),
            contract_version: "1.0.0".into(),
            contract_digest: cell_blueprint_function::contract_digest(&lib, "probe").unwrap(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "compound-command-test-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    LibraryCatalogEntry {
        library: Arc::new(lib),
        reference,
        package_source: None,
    }
}
fn plan(
    asset: db::AssetId,
    doc: &BlueprintProgramDocument,
    kind: BlueprintEditKind,
    revision: u64,
) -> SemanticActionRequest {
    let def = doc.attachment.inline_definition().unwrap();
    let plan = BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        GraphTarget::Definition {
            definition: def.id,
            graph: doc.main_graph,
        },
        &BlueprintEditor::from_graph_data(def.graph(doc.main_graph).unwrap()).unwrap(),
        kind,
    )
    .unwrap()
    .unwrap();
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: plan.target,
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn call(doc: &BlueprintProgramDocument) -> &NodeData {
    doc.attachment.inline_definition().unwrap().graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::LibraryCall)
        .unwrap()
}
fn authored(only: bool) -> (db::AssetId, Vec<u8>, LibraryCatalogEntry) {
    let mut ids = SequenceIdGenerator::new(354_000_000);
    let asset = ids.generate();
    let adapter = format_environment::prepared_adapter();
    let bytes = adapter.create_document(asset).unwrap();
    let doc = decode_program(&bytes).unwrap();
    let entry = entry(only);
    let action = plan(
        asset,
        &doc,
        BlueprintEditKind::CreateLibraryCall {
            entry: entry.clone(),
            position: math::Vec2::ZERO,
        },
        0,
    );
    let created = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
    assert!(!created.diff.changes.is_empty());
    (asset, created.bytes, entry)
}
fn compile(
    asset: db::AssetId,
    bytes: &[u8],
    catalog: &[LibraryCatalogEntry],
) -> Result<blueprint::CompiledProgram, ProgramCompileError> {
    let doc = decode_program(bytes).unwrap();
    let def = doc.attachment.inline_definition().unwrap();
    let project = SequenceIdGenerator::new(354_100_000)
        .generate::<db::ProjectId>()
        .into_raw();
    let owner = blueprint::SourceOwner {
        project,
        resource: asset.into_raw(),
        definition: def.id,
    };
    compile_definition(CompileDefinitionInput {
        owner,
        definition: def,
        library_catalog: catalog,
        source: blueprint::DefinitionSourceKey {
            definition: def.id,
            resource: blueprint::FrozenResourceRef {
                project,
                resource: asset.into_raw(),
                kind: ResourceKind::Blueprint,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: [7; 32],
                },
            },
        },
        required_bindings: &BTreeMap::new(),
        imports: &BTreeMap::new(),
        host_specs: &[],
        module: CompileModuleKind::Blueprint {
            main_graph: doc.main_graph,
        },
    })
}
fn edit(
    asset: db::AssetId,
    doc: &BlueprintProgramDocument,
    name: &str,
    field: impl ToString,
    value: SemanticValue,
    revision: u64,
) -> SemanticActionRequest {
    plan(
        asset,
        doc,
        BlueprintEditKind::SetProperty {
            node: call(doc).id,
            name: name.into(),
            value: function_library::override_value(field, value),
        },
        revision,
    )
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn compound_override_command_and_incremental_delta_normalize_atomically_and_reopen() {
    for parameter in [false, true] {
        let (asset, bytes, entry) = authored(false);
        let doc = decode_program(&bytes).unwrap();
        let def = doc.attachment.inline_definition().unwrap();
        let import = def.library_imports[0].id;
        let (name, field, value) = if parameter {
            (
                "blueprint.library_parameter",
                derive_parameter_id(namespace(), "probe", "options")
                    .unwrap()
                    .to_string(),
                owned_options(import),
            )
        } else {
            (
                "blueprint.library_input",
                derive_port_id(namespace(), "probe", CallablePortRole::Input, "rows")
                    .unwrap()
                    .to_string(),
                owned_rows(import, 0.1),
            )
        };
        let action = edit(
            asset,
            &doc,
            name,
            &field,
            behavior::author_value_semantic(&value),
            1,
        );
        let adapter = format_environment::prepared_adapter();
        let working = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        let complete = adapter.apply_action(asset, &bytes, 1, &action).unwrap();
        let delta = working
            .prepare_action(asset, 1, &action)
            .unwrap()
            .expect("compound property has a formal incremental delta");
        assert_eq!(
            working.encode(),
            bytes,
            "preparation/Draft changed author state"
        );
        let applied = working.transition(&delta.delta, false).unwrap();
        let saved = decode_program(&applied.encode()).unwrap();
        assert_eq!(saved, decode_program(&complete.bytes).unwrap());
        assert_eq!(encode_program(&saved).unwrap(), applied.encode());
        let restored = adapter
            .open_working_state(asset, &applied.encode())
            .unwrap()
            .unwrap();
        assert_eq!(restored.encode(), applied.encode());
        assert_eq!(
            applied.transition(&delta.delta, true).unwrap().encode(),
            bytes
        );
        assert_eq!(
            working
                .transition(&delta.delta, false)
                .unwrap()
                .transition(&delta.delta, true)
                .unwrap()
                .transition(&delta.delta, false)
                .unwrap()
                .encode(),
            applied.encode()
        );
        let mut expected = value;
        def.normalize_library_call_value(
            import,
            if parameter {
                ScalarType::Named(tid("options"))
            } else {
                ScalarType::Named(tid("rows"))
            },
            &ScalarConstraints::None,
            &mut expected,
        )
        .unwrap();
        let NodeProperty::LibraryCall(p) = &call(&saved).property else {
            panic!()
        };
        let actual = if parameter {
            &p.parameter_overrides[&field.parse().unwrap()]
        } else {
            &p.input_overrides[&field.parse().unwrap()]
        };
        assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
        assert_eq!(
            saved
                .attachment
                .inline_definition()
                .unwrap()
                .library_imports,
            def.library_imports
        );
        compile(asset, &applied.encode(), &[entry]).unwrap();
        let reset = edit(asset, &saved, name, &field, SemanticValue::Null, 2);
        let reset_delta = applied.prepare_action(asset, 2, &reset).unwrap().unwrap();
        assert_eq!(
            applied
                .transition(&reset_delta.delta, false)
                .unwrap()
                .encode(),
            bytes
        );
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn foreign_and_late_bad_compound_edits_leave_property_and_author_bytes_unchanged() {
    let (asset, bytes, _) = authored(false);
    let doc = decode_program(&bytes).unwrap();
    let import = doc.attachment.inline_definition().unwrap().library_imports[0].id;
    let port = derive_port_id(namespace(), "probe", CallablePortRole::Input, "rows").unwrap();
    let adapter = format_environment::prepared_adapter();
    let accepted = edit(
        asset,
        &doc,
        "blueprint.library_input",
        port,
        behavior::author_value_semantic(&owned_rows(import, 0.2)),
        1,
    );
    let bytes = adapter
        .apply_action(asset, &bytes, 1, &accepted)
        .unwrap()
        .bytes;
    let doc = decode_program(&bytes).unwrap();
    let def = doc.attachment.inline_definition().unwrap();
    let NodeProperty::LibraryCall(previous) = &call(&doc).property else {
        panic!()
    };
    assert!(
        !previous.input_overrides.is_empty(),
        "failures must preserve an already confirmed value"
    );
    let mut ids = SequenceIdGenerator::new(354_200_000);
    let mut cases = vec![rows()];
    let mut foreign = owned_rows(import, 0.1);
    if let AuthorValue::Array { ty, .. } = &mut foreign {
        *ty = PinType::LibraryType {
            import: ids.generate(),
            type_id: tid("rows"),
        };
    }
    cases.push(foreign);
    let mut wrong_outer = owned_rows(import, 0.1);
    if let AuthorValue::Array { ty, .. } = &mut wrong_outer {
        *ty = PinType::ImportedLibraryType {
            import: ids.generate(),
            library: import,
            type_id: tid("rows"),
        };
    }
    cases.push(wrong_outer);
    for which in 0..4 {
        let mut bad = owned_rows(import, 0.1);
        let AuthorValue::Array { items, .. } = &mut bad else {
            panic!()
        };
        let AuthorValue::Struct { fields, .. } = &mut items[0] else {
            panic!()
        };
        match which {
            0 => {
                fields.remove(&fid("maximum"));
            }
            1 => {
                fields.insert(fid("foreign"), AuthorValue::Integer(1));
            }
            2 => {
                fields.insert(
                    fid("state"),
                    AuthorValue::Enum {
                        ty: PinType::LibraryType {
                            import,
                            type_id: tid("state"),
                        },
                        variant: variant("foreign"),
                    },
                );
            }
            _ => {
                fields.insert(fid("gain"), AuthorValue::Number(3.));
            }
        }
        cases.push(bad);
    }
    let working = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    for value in cases {
        let mut property = call(&doc).property.clone();
        let before = property.clone();
        let semantic =
            function_library::override_value(port, behavior::author_value_semantic(&value));
        assert!(
            function_library::apply_override(
                def,
                &mut property,
                "blueprint.library_input",
                &semantic
            )
            .is_err()
        );
        assert_eq!(property, before);
        let action = edit(
            asset,
            &doc,
            "blueprint.library_input",
            port,
            behavior::author_value_semantic(&value),
            2,
        );
        assert!(adapter.apply_action(asset, &bytes, 2, &action).is_err());
        assert!(working.prepare_action(asset, 2, &action).is_err());
        assert_eq!(working.encode(), bytes);
    }
    let mut property = call(&doc).property.clone();
    let before = property.clone();
    let foreign: PortId = ids.generate();
    assert!(
        function_library::apply_override(
            def,
            &mut property,
            "blueprint.library_input",
            &function_library::override_value(
                foreign,
                behavior::author_value_semantic(&owned_rows(import, 0.1))
            )
        )
        .is_err()
    );
    assert_eq!(property, before);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn named_input_defaults_and_parameter_only_types_compile_into_actual_program_source() {
    for only in [false, true] {
        let (asset, bytes, entry) = authored(only);
        let doc = decode_program(&bytes).unwrap();
        let def = doc.attachment.inline_definition().unwrap();
        let import = def.library_imports[0].id;
        let program = compile(asset, &bytes, &[entry.clone()]).unwrap();
        let binding = &program.required_library_calls[0];
        let source = &program.library_type_sources[&import];
        assert!(Arc::ptr_eq(binding.type_source().unwrap(), source));
        let options_key = blueprint::TypeKey {
            source: blueprint::TypeSource::Library(source.clone()),
            id: tid("options"),
        };
        assert!(program.types.contains_key(&options_key));
        assert_eq!(
            binding.parameter_value_type(
                &derive_parameter_id(namespace(), "probe", "options").unwrap()
            ),
            Some(&blueprint::ValueType::Typed(options_key))
        );
        let mut expected = options();
        normalize(&entry.library, &mut expected, "options", Default::default()).unwrap();
        assert_eq!(
            format!(
                "{:?}",
                binding.parameters()
                    [&derive_parameter_id(namespace(), "probe", "options").unwrap()]
            ),
            format!("{expected:?}")
        );
        binding
            .preflight_parameter_projection(&program.types, Default::default())
            .unwrap();
        if !only {
            let port =
                derive_port_id(namespace(), "probe", CallablePortRole::Input, "rows").unwrap();
            let graph = &program.graphs[&doc.main_graph];
            let call_key = format!("editor_{}", call(&doc).id);
            let (from, _) = &graph.nodes[&call_key].inputs[&port.to_string()];
            let blueprint::NodeKind::Const { value } = &graph.nodes[from].kind else {
                panic!("typed default must use actual Program value")
            };
            let blueprint::Value::Array(values) = value else {
                panic!()
            };
            assert_eq!(values.ty().id, tid("rows"));
            assert!(Arc::ptr_eq(values.ty().source.library().unwrap(), source));
            blueprint::validate_typed_value(
                &program.types,
                &value.value_type(),
                value,
                Default::default(),
            )
            .unwrap();
            let projected = binding
                .project_inputs(
                    &program.types,
                    &BTreeMap::from([(port, value.clone())]),
                    Default::default(),
                )
                .unwrap();
            let mut expected = rows();
            normalize(&entry.library, &mut expected, "rows", Default::default()).unwrap();
            assert_eq!(format!("{:?}", projected["rows"]), format!("{expected:?}"));
        }
        assert!(compile(asset, &bytes, &[]).is_err());
        let mut changed = entry.clone();
        Arc::make_mut(&mut changed.library)
            .types
            .iter_mut()
            .find(|d| d.id == tid("options"))
            .unwrap()
            .name = "Foreign layout".into();
        assert!(compile(asset, &bytes, &[changed]).is_err());
    }
}
