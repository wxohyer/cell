use blueprint_buffer_functions::*;
use cell_blueprint_function::{
    buffer::{self, InputValue},
    *,
};
fn run(id: &str, data: Vec<u8>, limit: u32) -> NodeResult<buffer::CompletedOutputs> {
    let lib = blueprint_library("buffer-direct-1", vec![LibraryTarget::Native]).unwrap();
    lib.invoke_buffer_task_exact(
        &lib.exact_ref(id).unwrap(),
        buffer::CallArguments {
            inputs: [("input".into(), InputValue::Bytes(data))].into(),
            parameters: [("limit".into(), ScalarValue::Integer(limit.into()))].into(),
        },
        Default::default(),
    )
}
#[test]
fn actual_gzip_gunzip_roundtrip_and_header_crc_empty_binary_large() {
    for data in [
        vec![],
        (0..=255).collect(),
        vec![42; 1024 * 1024],
        (0..65536)
            .map(|i| ((i * 31 + i / 17) % 256) as u8)
            .collect(),
    ] {
        let compressed = run("gzip", data.clone(), 8388608)
            .unwrap()
            .buffers
            .remove("output")
            .unwrap();
        assert_eq!(&compressed[..3], &[0x1f, 0x8b, 8]);
        assert_eq!(&compressed[4..8], &[0, 0, 0, 0]);
        let roundtrip = run("gunzip", compressed, 8388608)
            .unwrap()
            .buffers
            .remove("output")
            .unwrap();
        assert_eq!(roundtrip, data);
    }
}
#[test]
fn corrupt_header_crc_truncated_and_trailing_are_business_errors_and_bomb_is_budget() {
    let compressed = run("gzip", vec![7; 8192], 8388608)
        .unwrap()
        .buffers
        .remove("output")
        .unwrap();
    for mut bad in [
        compressed.clone(),
        compressed.clone(),
        compressed[..compressed.len() - 2].to_vec(),
        {
            let mut b = compressed.clone();
            b.push(1);
            b
        },
    ] {
        if bad.len() == compressed.len() {
            if bad[0] == 0x1f {
                bad[0] = 0;
            }
        }
        let error = run("gunzip", bad, 8388608).unwrap_err();
        assert_eq!(error.kind(), NodeErrorKind::Business);
        assert_eq!(error.code(), "org.cell.buffer.codec");
    }
    let mut crc = compressed.clone();
    let n = crc.len();
    crc[n - 8] ^= 1;
    assert_eq!(
        run("gunzip", crc, 8388608).unwrap_err().kind(),
        NodeErrorKind::Business
    );
    assert_eq!(
        run("gunzip", compressed, 8191).unwrap_err().kind(),
        NodeErrorKind::BudgetExceeded
    );
    assert_eq!(
        run("gzip", vec![], 0).unwrap_err().kind(),
        NodeErrorKind::BudgetExceeded
    );
    let empty = run("gzip", vec![], 8388608)
        .unwrap()
        .buffers
        .remove("output")
        .unwrap();
    assert!(run("gunzip", empty, 0).unwrap().buffers["output"].is_empty());
}
#[test]
fn raw_metadata_matches_native_and_alias_mixed_tuple() {
    let raw = guest::decode_buffer_raw_library(blueprint_guest_record()).unwrap();
    let library = blueprint_library("buffer-direct-1", vec![LibraryTarget::Native]).unwrap();
    assert_eq!(raw.library, *library.spec());
    assert!(guest::decode_raw_library(blueprint_guest_record()).is_err());
    let outputs = library
        .invoke_buffer_task_exact(
            &library.exact_ref("byte_info").unwrap(),
            buffer::CallArguments {
                inputs: [
                    ("input".into(), InputValue::Bytes(vec![0, 255, 128])),
                    (
                        "weight".into(),
                        InputValue::Scalar(ScalarValue::Number(0.3)),
                    ),
                ]
                .into(),
                parameters: Default::default(),
            },
            Default::default(),
        )
        .unwrap();
    assert_eq!(outputs.buffers["output"], vec![0, 255, 128]);
    assert_eq!(outputs.scalars["length"], ScalarValue::Integer(3));
    assert_eq!(
        outputs.scalars["rounded"],
        ScalarValue::Number(f64::from(0.3f32))
    );
}

#[test]
fn utf8_source_and_view_are_real_tags_with_unicode_empty_and_invalid_encoding() {
    let lib = blueprint_library("buffer-direct-1", vec![LibraryTarget::Native]).unwrap();
    for text in ["", "Hello，Cell 函数库！🙂\n"] {
        let bytes = lib
            .invoke_buffer_task_exact(
                &lib.exact_ref("from_utf8").unwrap(),
                buffer::CallArguments {
                    inputs: [(
                        "text".into(),
                        InputValue::Scalar(ScalarValue::String(text.into())),
                    )]
                    .into(),
                    parameters: Default::default(),
                },
                Default::default(),
            )
            .unwrap()
            .buffers
            .remove("output")
            .unwrap();
        assert_eq!(bytes, text.as_bytes());
        let output = lib
            .invoke_buffer_task_exact(
                &lib.exact_ref("to_utf8").unwrap(),
                buffer::CallArguments {
                    inputs: [("input".into(), InputValue::Bytes(bytes))].into(),
                    parameters: Default::default(),
                },
                Default::default(),
            )
            .unwrap();
        assert_eq!(output.scalars["text"], ScalarValue::String(text.into()));
    }
    assert_eq!(
        lib.invoke_buffer_task_exact(
            &lib.exact_ref("to_utf8").unwrap(),
            buffer::CallArguments {
                inputs: [("input".into(), InputValue::Bytes(vec![0xff]))].into(),
                parameters: Default::default()
            },
            Default::default()
        )
        .unwrap_err()
        .kind(),
        NodeErrorKind::Business
    );
}
