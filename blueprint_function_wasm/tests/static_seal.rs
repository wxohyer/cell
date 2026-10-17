mod common;
use cell_blueprint_function::{guest::*, *};
use cell_blueprint_function_wasm::{ValidatedModule, pack::seal_module};

const LIBRARY: StaticLibrary = StaticLibrary {
    id: "org.example.pack",
    namespace: "8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",
    version: "1.0.0",
    name: "静态封装测试",
    description: "No guest execution",
    category: "测试",
    functions: &[StaticCallable {
        host_context: None,
        id: "empty",
        version: "1.0.0",
        name: "空结果",
        category: None,
        description: "",
        effect: CallableEffect::Compute,
        call_kind: CallableKind::Task,
        determinism: CallableDeterminism::InputDeterministic,
        query_epoch: QueryEpoch::None,
        state_model: CallableStateModel::Invocation,
        inputs: &[],
        parameters: &[],
        outputs: &[],
        capabilities: &[],
        errors: &[],
    }],
};
const RAW_LEN: usize = raw_record_len(&LIBRARY);
const RAW: [u8; RAW_LEN] = encode_raw_library(&LIBRARY);

#[test]
fn packer_seals_the_sdk_const_record_without_invoking_any_export() {
    let bytes = common::module(common::Options {
        custom_name: RAW_SECTION_NAME.into(),
        section_bytes: Some(RAW.to_vec()),
        ..Default::default()
    });
    assert!(
        ValidatedModule::validate(bytes.clone().into()).is_err(),
        "raw SDK bytes are not runnable admitted modules"
    );
    let sealed = seal_module(&bytes).unwrap();
    assert_eq!(sealed.section().library.id, "org.example.pack");
    assert_eq!(sealed.entry("empty").unwrap().entry_key, 0);
    assert_eq!(
        sealed.entry("empty").unwrap().contract_digest,
        contract_digest(&sealed.section().library, "empty").unwrap()
    );
    assert_ne!(&*sealed.bytes().as_ref(), bytes.as_slice());
    assert_eq!(
        seal_module(sealed.bytes()).unwrap().digest(),
        sealed.digest()
    );
    let names: Vec<_> = wasmparser::Parser::new(0)
        .parse_all(sealed.bytes())
        .filter_map(|payload| match payload.unwrap() {
            wasmparser::Payload::CustomSection(section) => Some(section.name().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(names, ["cell.blueprint.functions.v1"]);
}

#[test]
fn malformed_duplicate_or_trailing_raw_records_never_become_final_sections() {
    for raw in [
        vec![],
        RAW[..RAW.len() - 1].to_vec(),
        [RAW.as_slice(), &[0]].concat(),
    ] {
        let bytes = common::module(common::Options {
            custom_name: RAW_SECTION_NAME.into(),
            section_bytes: Some(raw),
            ..Default::default()
        });
        assert!(seal_module(&bytes).is_err());
    }
    let duplicate = common::module(common::Options {
        custom_name: RAW_SECTION_NAME.into(),
        section_bytes: Some(RAW.to_vec()),
        duplicate_section: true,
        ..Default::default()
    });
    assert!(seal_module(&duplicate).is_err());
}
