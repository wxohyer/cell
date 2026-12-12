use super::*;
use crate::{
    ValidatedModule,
    pack::{pack_library, seal_module},
    package::{PackageFile, read_zip, write_zip},
    unified_v2::{seal_node_v2_module, seal_object_module},
};
use wasm_encoder::{
    CodeSection, ExportKind, ExportSection, Function, FunctionSection, Instruction, MemorySection,
    MemoryType, Module, TypeSection, ValType::I32,
};

fn raw_module() -> Vec<u8> {
    let mut wasm = Module::new();
    let mut types = TypeSection::new();
    let mut functions = FunctionSection::new();
    let mut memory = MemorySection::new();
    let mut exports = ExportSection::new();
    let mut code = CodeSection::new();
    memory.memory(MemoryType {
        minimum: 1,
        maximum: Some(1),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    exports.export("memory", ExportKind::Memory, 0);
    for (index, (name, arity)) in [
        ("cell_node_v2_abi_version", 0),
        ("cell_node_v2_alloc", 1),
        ("cell_node_v2_invoke", 4),
    ]
    .into_iter()
    .enumerate()
    {
        types.ty().function(vec![I32; arity], [I32]);
        functions.function(index as u32);
        exports.export(name, ExportKind::Func, index as u32);
        let mut body = Function::new([]);
        body.instruction(&Instruction::I32Const(2));
        body.instruction(&Instruction::End);
        code.function(&body);
    }
    wasm.section(&types)
        .section(&functions)
        .section(&memory)
        .section(&exports)
        .section(&code);
    wasm.finish()
}

fn api() -> ObjectApi {
    let value = Field {
        key: "value".into(),
        ty: ScalarType::Integer,
        constraints: ScalarConstraints::Integer {
            min: Some(0),
            max: None,
        },
    };
    ObjectApi {
        library: LibraryIdentity {
            id: "org.example.counter".into(),
            namespace: "8e5b814c-0e90-47a2-ae2a-d0f4c40564c2".parse().unwrap(),
            version: "1.2.3".into(),
        },
        key: "counter".into(),
        constructor: "create".into(),
        fields: vec![value.clone()],
        events: vec!["reset".into(), "value".into()],
        methods: vec![Method {
            id: "add".into(),
            receiver: Receiver::Write,
            inputs: vec![value.clone()],
            outputs: vec![value],
            emits: vec!["value".into(), "reset".into()],
            errors: vec!["overflow".into()],
        }],
    }
}

#[test]
fn object_package_roundtrip_preserves_dispatch_and_ordered_scalar_projection() {
    let api = api();
    let sealed = seal_object_module(&raw_module(), &api).unwrap();
    let package = pack_library(
        vec![PackageFile::new(
            "code/counter.wasm",
            sealed.bytes().clone(),
        )],
        PackageFile::new("license.txt", b"test".to_vec()),
        vec![],
    )
    .unwrap();
    let reopened = read_zip(&write_zip(&package).unwrap()).unwrap();
    assert_eq!(package.digest(), reopened.digest());
    let module = &reopened.modules()["code/counter.wasm"];
    assert_eq!(module.bytes(), sealed.bytes());
    assert_eq!(module.object_module().unwrap().object_api(), Some(&api));
    let section = module.section();
    section.validate_projection().unwrap();
    assert_eq!(section.profile, "cell.node.v2");
    assert_eq!(section.abi_version, 2);
    assert_eq!(reopened.library().functions[0].id, "add");
    for (index, id) in ["create", "add"].into_iter().enumerate() {
        let reference = reopened.callable_ref(id).unwrap();
        assert_eq!(
            reference.implementation,
            ImplementationRef::Wasm {
                package_digest: package.digest().into(),
                module_digest: sealed.digest().into(),
                entry_key: index as u32,
                abi_version: 2,
                profile: "cell.node.v2".into(),
            }
        );
        let digest = contract_digest(reopened.library(), id).unwrap();
        reference
            .validate_against_library(reopened.library(), &digest, Default::default())
            .unwrap();
        let spec = &section.library.functions[index];
        assert_eq!(spec.name, format!("counter.{id}"));
        assert_eq!(spec.parameters[0].key, "object_slot");
        assert_eq!(
            spec.parameters[0].default,
            Some(AuthorValue::String("default".into()))
        );
        assert_eq!(spec.inputs[0].key, "input_value");
        assert_eq!(spec.outputs[0].constraints, api.fields[0].constraints);
    }
    assert!(reopened.callable_ref("missing").is_none());
    let method = &section.library.functions[1];
    assert_eq!(method.errors[0].code, "org.example.counter.overflow");
    assert_eq!(
        method
            .outputs
            .iter()
            .map(|p| p.key.as_str())
            .collect::<Vec<_>>(),
        ["state_value", "output_value", "event_value", "event_reset"]
    );
    assert_eq!(method.outputs[2].value_type, ScalarType::Integer);
    assert_eq!(
        method.outputs[2].constraints,
        ScalarConstraints::Integer {
            min: Some(0),
            max: Some(32)
        }
    );
}

#[test]
fn v1_sections_and_bare_node_manifests_cannot_claim_object_entry_points() {
    let raw = raw_module();
    let sealed = seal_object_module(&raw, &api()).unwrap();
    let bare = seal_node_v2_module(&raw, sealed.manifest()).unwrap();
    assert!(ValidatedModule::validate(bare.bytes().clone()).is_err());
    assert!(seal_module(bare.bytes()).is_err());
    let mut section = ModuleSection::from_object(&sealed).unwrap();
    let forged = serde_json_canonicalizer::to_vec(&section).unwrap();
    assert!(ModuleSection::decode(&forged).is_err());
    assert!(section.canonical_bytes().is_err());
    section.entries[1].entry_key = 2;
    assert!(section.validate_projection().is_err());
}

#[test]
fn longest_field_names_remain_distinct_stable_keys_with_full_labels() {
    let mut api = api();
    let key = "a".repeat(64);
    api.fields[0].key = key.clone();
    let create = callable(&api, None);
    assert!(stable_key_valid(&create.inputs[0].key));
    assert!(stable_key_valid(&create.outputs[0].key));
    assert_ne!(create.inputs[0].key, create.outputs[0].key);
    assert_eq!(create.inputs[0].name, key);
    assert_eq!(create, callable(&api, None));
}
