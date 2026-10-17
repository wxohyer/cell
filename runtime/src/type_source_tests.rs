//! Core nominal identity is not a frozen Runtime authority. Identical tests run
//! in Native or a wasm browser harness without adding any library type manifest.
use crate::*;
use blueprint::*;
use blueprint_definition::function_library::{LibraryIdentity, LibraryTarget};
use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
use std::{collections::BTreeMap, sync::Arc};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
fn definition() -> DefinitionSourceKey {
    DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: SystemIdGenerator.next_raw(),
            resource: SystemIdGenerator.next_raw(),
            kind: ResourceKind::BlueprintLibrary,
            version: ResourceVersion::Published {
                revision: SystemIdGenerator.next_raw(),
            },
        },
        definition: SystemIdGenerator.generate(),
    }
}
fn library_key(wasm: bool) -> TypeKey {
    let publication = if wasm {
        LibraryTypePublication::Wasm {
            package_digest: format!("sha256:{}", "b".repeat(64))
                .into_boxed_str()
                .into_string(),
        }
    } else {
        LibraryTypePublication::Builtin {
            release: "m4a-test".into(),
            targets: vec![LibraryTarget::Native],
        }
    };
    let package = wasm.then(|| blueprint_definition::LibraryPackageSource {
        project: SystemIdGenerator.next_raw(),
        asset: SystemIdGenerator.next_raw(),
        revision: SystemIdGenerator.next_raw(),
    });
    let source = LibraryTypeSource::new(
        LibraryIdentity {
            id: "test.runtime_types".into(),
            namespace: SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
        },
        "1".into(),
        format!("sha256:{}", "a".repeat(64))
            .into_boxed_str()
            .into_string(),
        publication,
        package,
    )
    .unwrap();
    TypeKey {
        source: TypeSource::Library(source),
        id: SystemIdGenerator.generate(),
    }
}
fn program(source: DefinitionSourceKey) -> CompiledProgram {
    CompiledProgram::new_with_source(
        SourceOwner {
            project: source.resource.project,
            resource: source.resource.resource,
            definition: source.definition,
        },
        source,
    )
    .unwrap()
}
fn assert_library(error: RuntimeError) {
    assert!(
        error
            .message
            .contains("library type source has no trusted Runtime manifest"),
        "{error}"
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn synthetic_library_identity_cannot_install_through_either_instance_entry() {
    for wasm in [false, true] {
        let source = definition();
        let key = library_key(wasm);
        let mut p = program(source);
        p.types.insert(
            key,
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Int,
                max_items: 2,
            },
        );
        let p = Arc::new(p);
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        session.freeze_resources(vec![source.resource]).unwrap();
        let owner = session.create_owner(OwnerKind::Blueprint, None).unwrap();
        let before = session.bytes_observation();
        let error = session
            .register_instance(owner, p.clone(), Default::default(), &NullHost)
            .unwrap_err();
        assert_library(error);
        let plan = InstanceBindingPlan {
            binding_owner: BindingOwner {
                project: source.resource.project,
                asset: source.resource.resource,
                slot: SystemIdGenerator.generate(),
            },
            endpoint_source: source.resource,
            definition_source: source,
            bindings: Default::default(),
            initial_values: Default::default(),
            variable_bindings: Default::default(),
            imports: Default::default(),
        };
        assert_library(
            session
                .register_instance_plan(owner, p, plan, &NullHost)
                .unwrap_err(),
        );
        assert!(session.instances.is_empty());
        assert!(session.prepared_programs.is_empty());
        assert_eq!(session.prepared_index_bytes, 0);
        assert_eq!(session.bytes_observation(), before);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn library_source_guard_precedes_cached_prepared_program_lookup() {
    let source = definition();
    let mut p = program(source);
    p.types.insert(
        library_key(false),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Int,
            max_items: 2,
        },
    );
    let p = Arc::new(p);
    // Seed the private cache with a generic Core synthetic plan: it has valid
    // nominal layout but no Runtime trust. Cache identity cannot supply trust.
    let prepared = PreparedProgram::prepare(p.clone()).unwrap();
    let bytes = prepared.index_bytes();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![source.resource]).unwrap();
    let owner = session.create_owner(OwnerKind::Blueprint, None).unwrap();
    session.prepared_programs.insert(
        Arc::as_ptr(&p) as usize,
        crate::instance::PreparedProgramRecord { prepared, bytes },
    );
    session.prepared_index_bytes = bytes;
    assert_library(
        session
            .register_instance(owner, p, Default::default(), &NullHost)
            .unwrap_err(),
    );
    assert!(session.instances.is_empty());
    assert_eq!(session.prepared_programs.len(), 1);
    assert_eq!(session.prepared_index_bytes, bytes);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn library_sources_in_kind_and_signature_cannot_hide_behind_scalar_pin_projection() {
    let source = definition();
    let key = library_key(false);
    let mut p = program(source);
    let mut graph = Graph::new();
    let mut node = Node::new(
        "tainted",
        NodeKind::Input {
            name: "input".into(),
            ty: ValueType::Typed(key.clone()),
        },
    );
    node.output_types.clear();
    node.output_types.insert("out".into(), ValueType::Int);
    graph.add_node(node);
    p.graphs
        .insert(SystemIdGenerator.generate(), Arc::new(graph));
    assert_library(
        crate::type_source_boundary::validate_program_type_sources(&p, &Default::default())
            .unwrap_err(),
    );
    p.graphs.clear();
    p.event_schemas.insert(
        SystemIdGenerator.generate(),
        vec![EntryPort {
            id: SystemIdGenerator.generate(),
            name: "input".into(),
            ty: ValueType::Typed(key.clone()),
        }],
    );
    assert_library(
        crate::type_source_boundary::validate_program_type_sources(&p, &Default::default())
            .unwrap_err(),
    );
    p.event_schemas.clear();
    let field = SystemIdGenerator.generate();
    let def_key = TypeKey {
        source: source.into(),
        id: SystemIdGenerator.generate(),
    };
    p.types.insert(
        def_key,
        CompiledTypeDeclaration::Struct {
            fields: [(
                field,
                CompiledStructField {
                    numeric: None,
                    name: "nested".into(),
                    data_type: ValueType::Typed(key),
                },
            )]
            .into(),
        },
    );
    assert_library(
        crate::type_source_boundary::validate_program_type_sources(&p, &Default::default())
            .unwrap_err(),
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn library_compounds_reject_at_owner_public_local_and_resume_value_gates() {
    let key = library_key(false);
    let table: TypeTable = [(
        key.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Int,
            max_items: 2,
        },
    )]
    .into();
    let foreign = Value::Array(TypedArrayValue::new(&table, key, vec![Value::Int(7)]).unwrap());
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let source = definition();
    let instance = session
        .register_instance(
            owner,
            Arc::new(program(source)),
            Default::default(),
            &NullHost,
        )
        .unwrap();
    let mut host = NullHost;
    session.mount_owner(owner, &mut host).unwrap();
    assert_library(
        session
            .validate_value_for_owner(owner, &foreign)
            .unwrap_err(),
    );
    assert_library(session.validate_value_references(&foreign).unwrap_err());
    assert_library(session.public_value(&foreign).unwrap_err());
    let event = SystemIdGenerator.generate();
    let port = SystemIdGenerator.generate();
    let payload = ResumePayload::Event {
        event,
        target: instance,
        values: [(port, foreign.clone())].into(),
    };
    assert_library(
        session
            .validate_resume_references(instance, &payload)
            .unwrap_err(),
    );
    let scope = InvocationScope {
        run: session.run_id(),
        owner,
        instance,
        invocation: SystemIdGenerator.generate(),
        task: SystemIdGenerator.generate(),
    };
    let mut bridge = crate::bridge::RuntimeHost {
        session: &mut session,
        dispatcher: &mut host,
    };
    assert!(
        bridge
            .validate_local_value(&scope, &foreign)
            .unwrap_err()
            .contains("trusted Runtime manifest")
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn definition_composites_keep_resource_handle_bytes_and_retirement_checks() {
    let source = definition();
    let key = TypeKey {
        source: source.into(),
        id: SystemIdGenerator.generate(),
    };
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![source.resource]).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let other = session.create_owner(OwnerKind::Ui, None).unwrap();
    let mut host = NullHost;
    session.mount_owner(owner, &mut host).unwrap();
    session.mount_owner(other, &mut host).unwrap();
    let object = session
        .register_object(owner, ObjectKind::UiWidget)
        .unwrap();
    let bytes = session.bytes_input(owner, &[1, 2, 3]).unwrap();
    let fields = [
        (
            SystemIdGenerator.generate(),
            CompiledStructField {
                numeric: None,
                name: "handle".into(),
                data_type: ValueType::Handle,
            },
        ),
        (
            SystemIdGenerator.generate(),
            CompiledStructField {
                numeric: None,
                name: "resource".into(),
                data_type: ValueType::Resource,
            },
        ),
        (
            SystemIdGenerator.generate(),
            CompiledStructField {
                numeric: None,
                name: "bytes".into(),
                data_type: ValueType::Bytes,
            },
        ),
    ];
    let mut values = BTreeMap::new();
    values.insert(fields[0].0, Value::Handle(RuntimeHandle::Object(object)));
    values.insert(fields[1].0, Value::Resource(source.resource));
    values.insert(fields[2].0, Value::Bytes(bytes));
    let table = [(
        key.clone(),
        CompiledTypeDeclaration::Struct {
            fields: fields.into(),
        },
    )]
    .into();
    let value = Value::Struct(TypedStructValue::new(&table, key, values).unwrap());
    session.validate_value_for_owner(owner, &value).unwrap();
    assert!(session.validate_value_for_owner(other, &value).is_err());
    assert!(session.public_value(&value).is_err());
    session.close_owner(owner, &mut host).unwrap();
    assert!(session.validate_value_for_owner(owner, &value).is_err());
}
