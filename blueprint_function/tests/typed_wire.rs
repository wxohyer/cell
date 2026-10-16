use cell_blueprint_function::{typed::*, *};
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(record, key = "sample", name = "Sample")]
struct Sample {
    #[blueprint(key = "count", min = 1)]
    count: u8,
    #[blueprint(key = "gain", min = 0.0, max = 2.0)]
    gain: f32,
    #[blueprint(key = "color")]
    color: Color,
}
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(list, key = "samples", name = "Samples", max_items = 4)]
struct Samples(Vec<Sample>);
#[blueprint_function(
    id = "transform",
    version = "1.0.0",
    pure,
    call = "task",
    deterministic,
    typed = true,
    inputs(samples(id = "samples")),
    parameters(scale(id = "scale", default = 1.0, min = 0.0, max = 2.0)),
    outputs(result(id = "result"), maximum(id = "maximum"))
)]
fn transform(mut samples: Samples, scale: f32) -> (Samples, i64) {
    for sample in &mut samples.0 {
        sample.gain *= scale;
    }
    (samples, i64::MAX)
}
blueprint_library! {id:"test.typed_wire",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",profile:"cell.typed.v1",guest:true,types:[Sample,Samples],functions:[transform]}
fn input(context: &DataContext<'_>) -> DataValue {
    Samples(vec![Sample {
        count: 7,
        gain: 0.1,
        color: Color([-0.0, 0.1, 1.0, 1.0]),
    }])
    .into_data(context)
    .unwrap()
}
#[test]
fn compiled_raw_guest_direct_typed_wire_and_complete_output_agree() {
    let guest = blueprint_guest_library().unwrap();
    // The raw-record accessor is intentionally exported only for Native tooling.
    // The remaining direct guest / Wire comparison is still checked on wasm.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let raw = cell_blueprint_function::typed::raw::decode_raw_library(blueprint_guest_record())
            .unwrap();
        assert_eq!(guest.spec(), &raw.library);
    }
    let library = guest.spec();
    let spec = &library.functions[0];
    let context = DataContext::new(library).unwrap();
    let request = cell_blueprint_function::typed::wire::encode_request(
        library,
        spec,
        cell_blueprint_function::typed::CallArguments {
            inputs: std::collections::BTreeMap::from([("samples".into(), input(&context))]),
            parameters: Default::default(),
        },
        Default::default(),
    )
    .unwrap();
    let args = cell_blueprint_function::typed::wire::decode_request(
        library,
        spec,
        &request,
        Default::default(),
    )
    .unwrap();
    assert_eq!(args.parameters["scale"], DataValue::Number(1.0));
    let output = guest
        .invoke_typed_task_body(0, args, Default::default())
        .unwrap();
    let (status, bytes) = cell_blueprint_function::typed::wire::encode_response(
        library,
        spec,
        Ok(output),
        Default::default(),
    )
    .unwrap();
    assert_eq!(status, 0);
    assert!(
        std::str::from_utf8(&bytes)
            .unwrap()
            .contains(&format!("\"value\":\"{}\"", i64::MAX))
    );
    let output = cell_blueprint_function::typed::wire::decode_response(
        library,
        spec,
        status,
        &bytes,
        Default::default(),
    )
    .unwrap();
    let values = Samples::from_data(&output.values()["result"], &context).unwrap();
    assert_eq!(values.0[0].gain, 0.1f32);
    assert_eq!(values.0[0].color.0[0].to_bits(), 0.0f32.to_bits());
    assert_eq!(output.values()["maximum"], DataValue::Integer(i64::MAX));
}
#[test]
fn typed_wire_rejects_missing_duplicate_unknown_source_ids_and_noncanonical_integer() {
    let guest = blueprint_guest_library().unwrap();
    let library = guest.spec();
    let spec = &library.functions[0];
    let context = DataContext::new(library).unwrap();
    let bytes = cell_blueprint_function::typed::wire::encode_request(
        library,
        spec,
        cell_blueprint_function::typed::CallArguments {
            inputs: std::collections::BTreeMap::from([("samples".into(), input(&context))]),
            parameters: Default::default(),
        },
        Default::default(),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let mut missing = value.clone();
    missing["parameters"] = serde_json::json!({});
    assert!(
        cell_blueprint_function::typed::wire::decode_request(
            library,
            spec,
            &serde_json::to_vec(&missing).unwrap(),
            Default::default()
        )
        .is_err()
    );
    let text = std::str::from_utf8(&bytes).unwrap().replacen(
        "\"wire_version\":1",
        "\"wire_version\":1,\"wire_version\":1",
        1,
    );
    assert!(
        cell_blueprint_function::typed::wire::decode_request(
            library,
            spec,
            text.as_bytes(),
            Default::default()
        )
        .is_err()
    );
    let mut extra = value.clone();
    extra["inputs"]["samples"]["unknown"] = serde_json::json!(1);
    assert!(
        cell_blueprint_function::typed::wire::decode_request(
            library,
            spec,
            &serde_json::to_vec(&extra).unwrap(),
            Default::default()
        )
        .is_err()
    );
    let mut duplicate = value.clone();
    let fields = duplicate["inputs"]["samples"]["items"][0]["fields"]
        .as_array_mut()
        .unwrap();
    fields.push(fields[0].clone());
    assert!(
        cell_blueprint_function::typed::wire::decode_request(
            library,
            spec,
            &serde_json::to_vec(&duplicate).unwrap(),
            Default::default()
        )
        .is_err()
    );
    let mut invalid = value;
    let field = invalid["inputs"]["samples"]["items"][0]["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|f| f["value"]["kind"] == "integer")
        .unwrap();
    field["value"]["value"] = serde_json::json!("07");
    assert!(
        cell_blueprint_function::typed::wire::decode_request(
            library,
            spec,
            &serde_json::to_vec(&invalid).unwrap(),
            Default::default()
        )
        .is_err()
    );
    assert!(
        cell_blueprint_function::wire::decode_request(spec, &bytes, Default::default()).is_err()
    );
}

#[test]
fn typed_wire_tightened_limits_are_symmetric_and_malformed_trees_are_bounded() {
    let guest = blueprint_guest_library().unwrap();
    let library = guest.spec();
    let spec = &library.functions[0];
    let context = DataContext::new(library).unwrap();
    for limits in [
        cell_blueprint_function::typed::wire::WireLimits {
            nodes: 0,
            ..Default::default()
        },
        cell_blueprint_function::typed::wire::WireLimits {
            max_depth: 0,
            ..Default::default()
        },
        cell_blueprint_function::typed::wire::WireLimits {
            string_bytes: 8,
            ..Default::default()
        },
    ] {
        assert!(
            cell_blueprint_function::typed::wire::encode_request(
                library,
                spec,
                cell_blueprint_function::typed::CallArguments {
                    inputs: std::collections::BTreeMap::from([("samples".into(), input(&context))]),
                    parameters: Default::default()
                },
                limits
            )
            .is_err()
        );
    }
    let malicious = format!(
        "{{\"wire_version\":1,\"outputs\":{{\"result\":[{}]}}}}",
        vec!["{\"a\":0}"; 16384].join(",")
    );
    let error = cell_blueprint_function::typed::wire::decode_response(
        library,
        spec,
        0,
        malicious.as_bytes(),
        Default::default(),
    )
    .unwrap_err();
    assert!(error.message().contains("allocation budget"), "{error:?}");
    let huge_key = format!("{{\"{}\":0}}", "x".repeat(90000));
    let error = cell_blueprint_function::typed::wire::decode_request(
        library,
        spec,
        huge_key.as_bytes(),
        Default::default(),
    )
    .unwrap_err();
    assert!(error.message().contains("key exceeds 64"), "{error:?}");
}
