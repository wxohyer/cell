use cell_blueprint_function::{typed::*, *};
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(record, key = "measurement", name = "Measurement")]
struct Measurement {
    #[blueprint(key = "count", min = 1)]
    count: u8,
    #[blueprint(key = "gain", min = 0.0, max = 2.0)]
    gain: f32,
}
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(list, key = "measurements", max_items = 4)]
struct Measurements(Vec<Measurement>);
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(tag_enum, key = "state")]
enum State {
    #[blueprint(key = "ready")]
    Ready,
    #[blueprint(key = "done")]
    Done,
}
#[blueprint_function(
    id = "transform",
    version = "1.0.0",
    pure,
    call = "function",
    deterministic,
    typed = true,
    inputs(measurements(id = "measurements")),
    parameters(scale(id = "scale", default = 1.0, min = 0.0, max = 2.0)),
    outputs(
        result(id = "result"),
        state(id = "state"),
        color(id = "color"),
        vector(id = "vector"),
        number(id = "number")
    )
)]
fn transform(
    mut measurements: Measurements,
    scale: f32,
) -> (Measurements, State, Color, Vector, f32) {
    for sample in &mut measurements.0 {
        sample.gain *= scale;
    }
    (
        measurements,
        State::Done,
        Color([-0.0, 0.1, 1.0, 1.0]),
        Vector([-0.0, 0.1, 1.0]),
        0.1,
    )
}
type Gain = f32;
#[blueprint_function(id="decimal",version="1.0.0",pure,call="function",deterministic,typed=true,inputs(value(id="value",default=0.1),zero(id="zero",default=-0.0)),outputs(result(id="result")))]
fn decimal(value: Gain, zero: Gain) -> Gain {
    value + zero
}
blueprint_library! {id:"test.typed_macro",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",profile:"cell.typed.v1",types:[Measurement,Measurements,State],functions:[transform,decimal]}
#[test]
fn actual_typed_function_and_explicit_library_macro_execute_nested_data_and_multiple_outputs() {
    let library = blueprint_library(
        "typed-macro-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap();
    let context = DataContext::new(library.spec()).unwrap();
    let input = Measurements(vec![Measurement {
        count: 7,
        gain: 0.1,
    }])
    .into_data(&context)
    .unwrap();
    let outputs = library
        .invoke_typed_exact(
            &library.exact_ref("transform").unwrap(),
            cell_blueprint_function::typed::CallArguments {
                inputs: std::collections::BTreeMap::from([("measurements".into(), input)]),
                parameters: std::collections::BTreeMap::from([(
                    "scale".into(),
                    DataValue::Number(2.0),
                )]),
            },
            DataLimits::default(),
        )
        .unwrap();
    let result = Measurements::from_data(&outputs.values()["result"], &context).unwrap();
    assert_eq!(
        result.0,
        vec![Measurement {
            count: 7,
            gain: 0.2
        }]
    );
    assert_eq!(
        State::from_data(&outputs.values()["state"], &context).unwrap(),
        State::Done
    );
    let color = Color::from_data(&outputs.values()["color"], &context).unwrap();
    let vector = Vector::from_data(&outputs.values()["vector"], &context).unwrap();
    assert_eq!(color.0[0].to_bits(), 0.0f32.to_bits());
    assert_eq!(vector.0[0].to_bits(), 0.0f64.to_bits());
    assert_eq!(
        outputs.values()["number"],
        DataValue::Number(f64::from(0.1f32))
    );
}

#[test]
fn alias_f32_static_and_native_defaults_have_identical_canonical_bits() {
    let library = blueprint_library("typed-macro-1", vec![LibraryTarget::Native]).unwrap();
    let spec = library
        .spec()
        .functions
        .iter()
        .find(|f| f.id == "decimal")
        .unwrap();
    let blueprint_definition::AuthorValue::Number(value) = spec.inputs[0].default.as_ref().unwrap()
    else {
        unreachable!()
    };
    assert_eq!(value.to_bits(), f64::from(0.1f32).to_bits());
    let blueprint_definition::AuthorValue::Number(zero) = spec.inputs[1].default.as_ref().unwrap()
    else {
        unreachable!()
    };
    assert_eq!(zero.to_bits(), 0.0f64.to_bits());
    let outputs = library
        .invoke_typed_exact(
            &library.exact_ref("decimal").unwrap(),
            Default::default(),
            DataLimits::default(),
        )
        .unwrap();
    assert_eq!(
        outputs.values()["result"],
        DataValue::Number(f64::from(0.1f32))
    );
}
