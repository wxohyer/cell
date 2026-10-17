//! Public constructor and transport regressions; candidates carry no Runtime source.
use blueprint_definition::{
    AuthorValue, PinType, StructFieldDeclaration, TypeDeclaration, TypeDeclarationKind,
};
use cell_blueprint_function::{typed as data, *};
use std::{cell::Cell, collections::BTreeMap};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

thread_local! {
    static BODY_CALLS: Cell<usize> = const { Cell::new(0) };
    static OUTPUT_CONVERSIONS: Cell<usize> = const { Cell::new(0) };
}
fn reset() {
    BODY_CALLS.with(|n| n.set(0));
    OUTPUT_CONVERSIONS.with(|n| n.set(0));
}
fn body_calls() -> usize {
    BODY_CALLS.with(Cell::get)
}
fn namespace() -> CellId {
    "249b738d-a0ec-46ef-8a3d-6cc1c797371d".parse().unwrap()
}
fn identity() -> LibraryIdentity {
    LibraryIdentity {
        id: "test.registration".into(),
        namespace: namespace(),
        version: "1.0.0".into(),
    }
}
fn port(key: &str, default: Option<AuthorValue>) -> CallablePortSpec {
    CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type: ScalarType::Boolean,
        default,
        constraints: ScalarConstraints::None,
    }
}
fn spec() -> CallableSpec {
    CallableSpec {
        host_context: None,
        id: "probe".into(),
        version: "1.0.0".into(),
        name: "Probe".into(),
        category: "Data".into(),
        description: String::new(),
        effect: CallableEffect::Compute,
        call_kind: CallableKind::Function,
        determinism: CallableDeterminism::InputDeterministic,
        query_epoch: QueryEpoch::None,
        state_model: CallableStateModel::Invocation,
        inputs: vec![port("input", Some(AuthorValue::Boolean(true)))],
        parameters: vec![],
        outputs: vec![],
        capabilities: vec![],
        errors: vec![],
    }
}
fn scalar_body(_: &PreparedInputs) -> NodeResult<OwnedOutputs> {
    BODY_CALLS.with(|n| n.set(n.get() + 1));
    OwnedOutputs::from_return((), &[])
}
fn typed_body(_: &data::PreparedInputs<'_>) -> NodeResult<data::OwnedOutputs> {
    BODY_CALLS.with(|n| n.set(n.get() + 1));
    Ok(data::OwnedOutputs::default())
}
fn buffer_body(
    _: &buffer::PreparedInputs,
    _: &mut buffer::BufferContext<'_>,
) -> NodeResult<buffer::OwnedOutputs> {
    BODY_CALLS.with(|n| n.set(n.get() + 1));
    buffer::OwnedOutputs::from_return((), &[])
}

#[derive(Clone, Copy, Debug)]
enum Profile {
    NativeScalar,
    GuestScalar,
    NativeBuffer,
    GuestBuffer,
    NativeTyped,
    GuestTyped,
}
const PROFILES: [Profile; 6] = [
    Profile::NativeScalar,
    Profile::GuestScalar,
    Profile::NativeBuffer,
    Profile::GuestBuffer,
    Profile::NativeTyped,
    Profile::GuestTyped,
];
fn register(
    profile: Profile,
    mut specs: Vec<CallableSpec>,
    types: Vec<TypeDeclaration>,
) -> NodeResult<()> {
    let invoker = match profile {
        Profile::NativeTyped | Profile::GuestTyped => NativeInvoker::TypedCompute(typed_body),
        Profile::NativeBuffer | Profile::GuestBuffer => NativeInvoker::BufferCompute(buffer_body),
        _ => NativeInvoker::Compute(scalar_body),
    };
    if matches!(
        profile,
        Profile::GuestScalar | Profile::GuestBuffer | Profile::GuestTyped | Profile::NativeBuffer
    ) {
        for s in &mut specs {
            s.call_kind = CallableKind::Task;
        }
    }
    let calls = specs
        .into_iter()
        .map(|s| NativeCallable::new(s, invoker))
        .collect();
    let targets = vec![LibraryTarget::Native, LibraryTarget::Web];
    match profile {
        Profile::NativeScalar => NativeLibrary::new(
            identity(),
            "Bounds".into(),
            "".into(),
            calls,
            "bounds-1".into(),
            targets,
        )
        .map(|_| ()),
        Profile::NativeBuffer => NativeLibrary::new_buffer(
            identity(),
            "Bounds".into(),
            "".into(),
            calls,
            "bounds-1".into(),
            targets,
        )
        .map(|_| ()),
        Profile::NativeTyped => NativeLibrary::new_typed(
            identity(),
            "Bounds".into(),
            "".into(),
            types,
            calls,
            "bounds-1".into(),
            targets,
        )
        .map(|_| ()),
        Profile::GuestScalar => {
            guest::GuestLibrary::new(identity(), "Bounds".into(), "".into(), calls).map(|_| ())
        }
        Profile::GuestBuffer => {
            guest::GuestLibrary::new_buffer(identity(), "Bounds".into(), "".into(), calls)
                .map(|_| ())
        }
        Profile::GuestTyped => {
            guest::GuestLibrary::new_typed(identity(), "Bounds".into(), "".into(), types, calls)
                .map(|_| ())
        }
    }
}
fn expect_all(make: impl Fn() -> Vec<CallableSpec>, kind: NodeErrorKind) {
    for profile in PROFILES {
        reset();
        let e = register(profile, make(), vec![]).unwrap_err();
        assert_eq!(e.kind(), kind, "{profile:?}: {e}");
        assert_eq!(body_calls(), 0, "{profile:?}");
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn all_six_public_profiles_accept_the_valid_control_and_reject_compound_primitive_defaults() {
    for profile in PROFILES {
        assert!(
            register(profile, vec![spec()], vec![]).is_ok(),
            "{profile:?}"
        );
    }
    expect_all(
        || {
            let mut s = spec();
            s.inputs[0].default = Some(AuthorValue::Array {
                ty: PinType::NamedType(derive_type_id(namespace(), "untrusted").unwrap()),
                items: vec![AuthorValue::Boolean(true)],
            });
            vec![s]
        },
        NodeErrorKind::InvalidContract,
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn deep_primitive_defaults_retain_budget_kind_in_every_public_registration_profile() {
    expect_all(
        || {
            let mut v = AuthorValue::Boolean(true);
            for _ in 0..40 {
                v = AuthorValue::Array {
                    ty: PinType::NamedType(derive_type_id(namespace(), "deep").unwrap()),
                    items: vec![v],
                };
            }
            let mut s = spec();
            s.inputs[0].default = Some(v);
            vec![s]
        },
        NodeErrorKind::BudgetExceeded,
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn oversized_metadata_is_budget_failure_before_any_registered_body() {
    for location in 0..4 {
        expect_all(
            || {
                let mut s = spec();
                match location {
                    0 => s.description = "x".repeat(1024 * 1024 + 1),
                    1 => s.inputs[0].key = "x".repeat(65536),
                    2 => s.inputs[0].name = "x".repeat(65536),
                    _ => s.errors.push(CallableErrorSpec {
                        code: "test.registration.bad".into(),
                        name: "Bad".into(),
                        description: "x".repeat(65536),
                        retryable: false,
                    }),
                }
                vec![s]
            },
            NodeErrorKind::BudgetExceeded,
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn function_group_error_capability_and_whole_library_inventories_are_bounded() {
    for inventory in 0..5 {
        expect_all(
            || match inventory {
                0 => (0..257)
                    .map(|i| {
                        let mut s = spec();
                        s.id = format!("probe{i}");
                        s
                    })
                    .collect(),
                1 => {
                    let mut s = spec();
                    s.inputs = (0..257).map(|i| port(&format!("input{i}"), None)).collect();
                    vec![s]
                }
                2 => {
                    let mut s = spec();
                    s.errors = (0..65)
                        .map(|i| CallableErrorSpec {
                            code: format!("test.registration.error{i}"),
                            name: "Error".into(),
                            description: String::new(),
                            retryable: false,
                        })
                        .collect();
                    vec![s]
                }
                3 => {
                    let mut s = spec();
                    s.capabilities = (0..65).map(|i| format!("test.capability{i}")).collect();
                    vec![s]
                }
                _ => (0..17)
                    .map(|i| {
                        let mut s = spec();
                        s.id = format!("probe{i}");
                        s.inputs = (0..256).map(|j| port(&format!("input{j}"), None)).collect();
                        s
                    })
                    .collect(),
            },
            NodeErrorKind::BudgetExceeded,
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn default_text_is_part_of_the_whole_registration_text_budget() {
    expect_all(
        || {
            let mut s = spec();
            s.inputs = (0..17)
                .map(|i| {
                    let mut p = port(
                        &format!("text{i}"),
                        Some(AuthorValue::String("x".repeat(65536))),
                    );
                    p.value_type = ScalarType::String;
                    p
                })
                .collect();
            vec![s]
        },
        NodeErrorKind::BudgetExceeded,
    );
}

fn typed_library(
    s: CallableSpec,
    types: Vec<TypeDeclaration>,
    body: data::TypedInvoker,
) -> NativeLibrary {
    NativeLibrary::new_typed(
        identity(),
        "Bounds".into(),
        "".into(),
        types,
        vec![NativeCallable::new(s, NativeInvoker::TypedCompute(body))],
        "bounds-1".into(),
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
fn invoke(lib: &NativeLibrary, limits: data::DataLimits) -> NodeResult<data::OwnedOutputs> {
    lib.invoke_typed_exact(
        &lib.exact_ref("probe").unwrap(),
        data::CallArguments::default(),
        limits,
    )
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn single_sparse_input_and_parameter_maps_require_credit_before_body() {
    for parameter in [false, true] {
        let mut s = spec();
        if parameter {
            let p = s.inputs.remove(0);
            s.parameters.push(CallableParameterSpec {
                key: p.key,
                name: p.name,
                value_type: p.value_type,
                default: p.default,
                constraints: p.constraints,
            });
        }
        let lib = typed_library(s, vec![], typed_body);
        reset();
        let e = invoke(
            &lib,
            data::DataLimits {
                total_bytes: 1024,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(e.kind(), NodeErrorKind::BudgetExceeded);
        assert_eq!(body_calls(), 0);
        invoke(&lib, Default::default()).unwrap();
        assert_eq!(body_calls(), 1);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn sparse_record_default_and_top_map_are_both_charged_before_body() {
    let ty = derive_type_id(namespace(), "record").unwrap();
    let field = derive_type_field_id(namespace(), "record", "flag").unwrap();
    let declaration = TypeDeclaration {
        id: ty,
        name: "Record".into(),
        body: TypeDeclarationKind::Struct {
            fields: vec![StructFieldDeclaration {
                id: field,
                name: "Flag".into(),
                data_type: PinType::Boolean,
                numeric: None,
            }],
        },
    };
    let mut s = spec();
    s.inputs[0].value_type = ScalarType::Named(ty);
    s.inputs[0].default = Some(AuthorValue::Struct {
        ty: PinType::NamedType(ty),
        fields: BTreeMap::from([(field, AuthorValue::Boolean(true))]),
    });
    let lib = typed_library(s, vec![declaration], typed_body);
    reset();
    let e = invoke(
        &lib,
        data::DataLimits {
            total_bytes: 4000,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(e.kind(), NodeErrorKind::BudgetExceeded);
    assert_eq!(body_calls(), 0);
    invoke(&lib, Default::default()).unwrap();
    assert_eq!(body_calls(), 1);
}

struct OutputProbe;
impl data::BlueprintData for OutputProbe {
    const DATA_TYPE: data::StaticDataType = data::StaticDataType::Primitive(ScalarType::Boolean);
    fn from_data(_: &AuthorValue, _: &data::DataContext<'_>) -> NodeResult<Self> {
        Ok(Self)
    }
    fn into_data(self, _: &data::DataContext<'_>) -> NodeResult<AuthorValue> {
        OUTPUT_CONVERSIONS.with(|n| n.set(n.get() + 1));
        Ok(AuthorValue::Boolean(true))
    }
}
fn output_body(inputs: &data::PreparedInputs<'_>) -> NodeResult<data::OwnedOutputs> {
    BODY_CALLS.with(|n| n.set(n.get() + 1));
    data::OwnedOutputs::from_return(OutputProbe, &["result"], inputs.context())
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn sparse_from_return_map_reserves_before_public_body_conversion() {
    let mut s = spec();
    s.inputs.clear();
    s.outputs = vec![port("result", None)];
    let lib = typed_library(s, vec![], output_body);
    reset();
    let e = invoke(
        &lib,
        data::DataLimits {
            total_bytes: 1024,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(e.kind(), NodeErrorKind::BudgetExceeded);
    assert_eq!(body_calls(), 1);
    assert_eq!(OUTPUT_CONVERSIONS.with(Cell::get), 0);
    let out = invoke(&lib, Default::default()).unwrap();
    assert_eq!(out.values()["result"], AuthorValue::Boolean(true));
    assert_eq!(OUTPUT_CONVERSIONS.with(Cell::get), 1);
}

fn text(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend_from_slice(&(value.len() as u32).to_le_bytes());
    bytes.extend_from_slice(value.as_bytes());
}
fn count(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}
/// Hand-encoded valid CELLBTF1 grammar: a List of complete 256-field Records.
/// Raw input is tiny compared with the conservative map allocation contract.
fn raw_records(rows: u32) -> Vec<u8> {
    let mut b = b"CELLBTF1".to_vec();
    count(&mut b, 0);
    for s in [
        "test.registration",
        "249b738d-a0ec-46ef-8a3d-6cc1c797371d",
        "1.0.0",
        "Bounds",
        "",
        "Data",
    ] {
        text(&mut b, s);
    }
    count(&mut b, 2);
    text(&mut b, "record");
    text(&mut b, "Record");
    b.push(0);
    count(&mut b, 256);
    for i in 0..256 {
        let key = format!("field{i}");
        text(&mut b, &key);
        text(&mut b, &key);
        b.push(0);
        b.push(0);
    }
    text(&mut b, "rows");
    text(&mut b, "Rows");
    b.push(1);
    b.push(255);
    text(&mut b, "record");
    count(&mut b, 4);
    b.push(0);
    count(&mut b, 1);
    text(&mut b, "probe");
    text(&mut b, "1.0.0");
    text(&mut b, "Probe");
    b.push(0);
    text(&mut b, "");
    b.push(0);
    count(&mut b, 1);
    text(&mut b, "input");
    text(&mut b, "Input");
    b.push(255);
    text(&mut b, "rows");
    b.push(1);
    b.push(6);
    text(&mut b, "rows");
    count(&mut b, rows);
    for _ in 0..rows {
        b.push(7);
        text(&mut b, "record");
        count(&mut b, 256);
        for i in 0..256 {
            text(&mut b, &format!("field{i}"));
            b.push(0);
            b.push(1);
        }
    }
    b.push(0);
    count(&mut b, 0);
    count(&mut b, 0);
    count(&mut b, 0);
    let payload = (b.len() - 12) as u32;
    b[8..12].copy_from_slice(&payload.to_le_bytes());
    b
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn typed_raw_single_default_budget_applies_even_when_raw_input_is_small() {
    let good = raw_records(1);
    assert!(good.len() < 1024 * 1024);
    let decoded = data::raw::decode_raw_library(&good).unwrap();
    assert_eq!(decoded.library.functions[0].inputs.len(), 1);
    let bad = raw_records(3);
    assert!(bad.len() < 1024 * 1024);
    let e = data::raw::decode_raw_library(&bad).unwrap_err();
    assert_eq!(e.kind(), NodeErrorKind::BudgetExceeded, "{e}");
    assert!(e.message().contains("single default"), "{e}");
}

fn raw_string(length: usize) -> Vec<u8> {
    let mut b = b"CELLBTF1".to_vec();
    count(&mut b, 0);
    for s in [
        "test.registration",
        "249b738d-a0ec-46ef-8a3d-6cc1c797371d",
        "1.0.0",
        "Bounds",
        "",
        "Data",
    ] {
        text(&mut b, s);
    }
    count(&mut b, 0);
    count(&mut b, 1);
    text(&mut b, "probe");
    text(&mut b, "1.0.0");
    text(&mut b, "Probe");
    b.push(0);
    text(&mut b, "");
    b.push(0);
    count(&mut b, 1);
    text(&mut b, "input");
    text(&mut b, "Input");
    b.push(3);
    b.push(1);
    b.push(3);
    text(&mut b, &"x".repeat(length));
    b.push(0);
    count(&mut b, 0);
    count(&mut b, 0);
    count(&mut b, 0);
    let payload = (b.len() - 12) as u32;
    b[8..12].copy_from_slice(&payload.to_le_bytes());
    b
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn typed_raw_string_and_container_limits_keep_budget_error_kind() {
    data::raw::decode_raw_library(&raw_string(65536)).unwrap();
    let error = data::raw::decode_raw_library(&raw_string(65537)).unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::BudgetExceeded, "{error}");
    let mut bytes = raw_records(3);
    let mut marker = vec![6];
    text(&mut marker, "rows");
    count(&mut marker, 3);
    let position = bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap();
    let offset = position + marker.len() - 4;
    bytes[offset..offset + 4].copy_from_slice(&4097u32.to_le_bytes());
    let error = data::raw::decode_raw_library(&bytes).unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::BudgetExceeded, "{error}");
    assert!(error.message().contains("container count"), "{error}");
}
