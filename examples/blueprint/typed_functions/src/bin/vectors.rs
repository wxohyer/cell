use cell_blueprint_function::typed::*;
use cell_function_typed_fixture::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let guest = blueprint_guest_library()?;
    let library = guest.spec();
    let spec = &library.functions[0];
    let context = DataContext::new(library)?;
    let mut cases = Vec::new();
    for (name, gain, scale) in [
        ("nested-canonical", 0.1f32, 1.0f32),
        ("negative-zero", -0.0, 1.0),
        ("business-range", 1.5, 2.0),
    ] {
        let value = Samples(vec![Sample {
            count: 255,
            gain,
            color: Color([-0.0, 0.1, 1.0, 1.0]),
            position: Vector([-0.0, 1.25, 2.0]),
        }])
        .into_data(&context)?;
        let bytes = cell_blueprint_function::typed::wire::encode_request(
            library,
            spec,
            CallArguments {
                inputs: std::collections::BTreeMap::from([("samples".into(), value)]),
                parameters: std::collections::BTreeMap::from([(
                    "scale".into(),
                    DataValue::Number(f64::from(scale)),
                )]),
            },
            Default::default(),
        )?;
        let args = cell_blueprint_function::typed::wire::decode_request(
            library,
            spec,
            &bytes,
            Default::default(),
        )?;
        let result = guest.invoke_typed_task_body(0, args, Default::default());
        let (status, expected) = cell_blueprint_function::typed::wire::encode_response(
            library,
            spec,
            result,
            Default::default(),
        )?;
        let mut case = serde_json::json!({"name":name,"function_id":"transform","request":serde_json::from_slice::<serde_json::Value>(&bytes)?});
        case[if status == 0 {
            "expected"
        } else {
            "expected_error_wire"
        }] = serde_json::from_slice(&expected)?;
        cases.push(case);
    }
    let request = cases[0]["request"].clone();
    for (name, mutated) in [
        ("incomplete-parameters", {
            let mut v = request.clone();
            v["parameters"] = serde_json::json!({});
            v
        }),
        ("wrong-type-id", {
            let mut v = request.clone();
            v["inputs"]["samples"]["type_id"] =
                serde_json::json!("bptype:00000000-0000-0000-0000-000000000000");
            v
        }),
        ("narrow-integer-overflow", {
            let mut v = request.clone();
            for f in v["inputs"]["samples"]["items"][0]["fields"]
                .as_array_mut()
                .unwrap()
            {
                if f["value"]["kind"] == "integer" {
                    f["value"]["value"] = serde_json::json!("256");
                }
            }
            v
        }),
    ] {
        cases.push(serde_json::json!({"name":name,"function_id":"transform","request":mutated,"expect_host_kind":"input"}));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"schema_version":1,"profile":"cell.typed.v1","module":"cell_function_typed_fixture.wasm","cases":cases,"performance":{"case":"nested-canonical","iterations":10},"source":{"expected_values":"direct-rust-typed-task-body"}})
        )?
    );
    Ok(())
}
