#![cfg(all(feature = "macros", not(target_arch = "wasm32")))]

use cell_blueprint_function::{guest, *};

type NumberAlias = f64;
type ResultAlias = NodeResult<(NumberAlias, String)>;

#[blueprint_function(
    id = "sample",
    version = "1.0.0",
    pure,
    call = "task",
    deterministic,
    inputs(value(id = "value", default = 0.5, min = 0.0, max = 1.0)),
    parameters(count(id = "count", default = 2, min = 0, max = 4)),
    outputs(number(id = "number"), text(id = "text", max_bytes = 32))
)]
fn sample(value: NumberAlias, count: i64) -> ResultAlias {
    Ok((value * count as f64, format!("{count} 次")))
}

#[blueprint_function(
    id = "hidden",
    version = "1.0.0",
    pure,
    call = "task",
    outputs(result(id = "result"))
)]
fn hidden() -> i64 {
    7
}

blueprint_library! {
    id:"org.example.guest",namespace:"bb1f0127-d977-4f44-995a-82b5dba0f117",version:"1.0.0",
    name:"静态测试库",category:"静态类型",guest:true,functions:[sample],
}

#[test]
fn compiler_record_preserves_actual_alias_types_defaults_and_explicit_exports() {
    let record = guest::decode_raw_library(blueprint_guest_record()).unwrap();
    let guest = blueprint_guest_library().unwrap();
    assert_eq!(&record.library, guest.spec());
    assert_eq!(
        record.entries,
        vec![guest::GuestEntry {
            function_id: "sample".into(),
            entry_key: 0
        }]
    );
    assert_eq!(
        record.library.functions[0].inputs[0].value_type,
        ScalarType::Number
    );
    assert_eq!(
        record.library.functions[0].outputs[1].value_type,
        ScalarType::String
    );
    assert_eq!(record.library.functions[0].category, "静态类型");
    assert_eq!(hidden(), 7);
    let result = guest
        .invoke_task_body(0, CallArguments::default(), Default::default())
        .unwrap();
    assert_eq!(result.values()["number"], ScalarValue::Number(1.0));
    assert_eq!(result.values()["text"], ScalarValue::String("2 次".into()));
    let native = blueprint_library("test", vec![LibraryTarget::Native]).unwrap();
    assert_eq!(
        native
            .invoke_exact(
                &native.exact_ref("sample").unwrap(),
                CallArguments::default(),
                NativeCallContext::None,
                Default::default()
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::UnsupportedCall
    );
}

#[test]
fn truncated_oversized_duplicate_tail_and_invalid_utf8_records_are_rejected() {
    let bytes = blueprint_guest_record();
    for length in 0..bytes.len() {
        let mut cut = bytes[..length].to_vec();
        if length >= 12 {
            cut[8..12].copy_from_slice(&((length - 12) as u32).to_le_bytes());
        }
        assert!(
            guest::decode_raw_library(&cut).is_err(),
            "accepted truncation {length}"
        );
    }
    let mut trailing = bytes.to_vec();
    trailing.push(0);
    assert!(guest::decode_raw_library(&trailing).is_err());
    let length = trailing.len() - 12;
    trailing[8..12].copy_from_slice(&(length as u32).to_le_bytes());
    assert!(guest::decode_raw_library(&trailing).is_err());
    let mut bad = bytes.to_vec();
    bad[16] = 0xff;
    assert!(guest::decode_raw_library(&bad).is_err());
    assert!(guest::decode_raw_library(&vec![0; guest::RAW_RECORD_MAX_BYTES + 1]).is_err());
}

#[test]
fn untrusted_lengths_and_nonfinite_scalar_bits_cannot_reach_descriptor_acceptance() {
    let bytes = blueprint_guest_record();
    let mut bad = bytes.to_vec();
    bad[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(guest::decode_raw_library(&bad).is_err());
    let mut bad = bytes.to_vec();
    let finite = 0.5f64.to_bits().to_le_bytes();
    let position = bad.windows(8).position(|bytes| bytes == finite).unwrap();
    bad[position..position + 8].copy_from_slice(&f64::INFINITY.to_bits().to_le_bytes());
    assert!(guest::decode_raw_library(&bad).is_err());
}

#[test]
fn manually_forged_bytes_raw_type_tag_is_rejected_without_sealing_or_execution() {
    let mut raw = blueprint_guest_record().to_vec();
    // First input has identical stable key and name; locate its length-prefixed
    // metadata rather than relying on an implementation-dependent absolute offset.
    let mut prefix = Vec::new();
    for _ in 0..2 {
        prefix.extend_from_slice(&5u32.to_le_bytes());
        prefix.extend_from_slice(b"value");
    }
    let offset = raw
        .windows(prefix.len())
        .position(|bytes| bytes == prefix)
        .unwrap()
        + prefix.len();
    assert_eq!(
        raw[offset], 2,
        "fixture's actual Rust alias remains Number64"
    );
    raw[offset] = 5; // Not an admitted scalar ABI tag.
    let error = guest::decode_raw_library(&raw).unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::InvalidContract);
    assert!(error.message().contains("bytes is unsupported"));
}
