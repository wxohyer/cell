use blueprint_definition::{AuthorValue, PinType, TypeDeclarationKind};
use cell_blueprint_function::{typed::*, *};
type Gain = f32;
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(record, key = "sample", name = "Sample")]
struct Sample {
    #[blueprint(key = "count", min = 1)]
    count: u8,
    #[blueprint(key = "gain", min = 0.0, max = 2.0)]
    gain: Gain,
    #[blueprint(key = "tint")]
    tint: Color,
    #[blueprint(key = "position")]
    position: Vector,
}
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(list, key = "samples", name = "Samples", max_items = 4)]
struct Samples(Vec<Sample>);
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(tag_enum, key = "state", name = "State")]
enum State {
    #[blueprint(key = "ready")]
    Ready,
    #[blueprint(key = "done")]
    Done,
}
fn description() -> LibrarySpec {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.types = [
        Sample::DECLARATION,
        Samples::DECLARATION,
        State::DECLARATION,
    ]
    .into_iter()
    .map(|d| d.unwrap().resolve(library.namespace).unwrap())
    .collect();
    library
}
fn sample() -> Sample {
    Sample {
        count: 7,
        gain: 0.1,
        tint: Color([-0.0, 0.1, 1.0, 1.0]),
        position: Vector([-0.0, 0.1, 1.0]),
    }
}
#[test]
fn derive_record_list_enum_use_one_declaration_and_actual_alias_numeric_traits() {
    let library = description();
    let context = DataContext::new(&library).unwrap();
    let TypeDeclarationKind::Struct { fields } = &library.types[0].body else {
        unreachable!()
    };
    assert_eq!(
        fields[0].numeric.as_ref().unwrap().constraints,
        ScalarConstraints::Integer {
            min: Some(1),
            max: Some(255)
        }
    );
    assert_eq!(
        fields[1].numeric.as_ref().unwrap().value_type,
        ScalarType::Number32
    );
    let expected = Samples(vec![sample()]);
    let value = Samples(vec![sample()]).into_data(&context).unwrap();
    let decoded = Samples::from_data(&value, &context).unwrap();
    assert_eq!(decoded.0[0].count, expected.0[0].count);
    assert_eq!(decoded.0[0].gain, expected.0[0].gain);
    assert_eq!(decoded.0[0].tint.0[0].to_bits(), 0.0f32.to_bits());
    assert_eq!(decoded.0[0].position.0[0].to_bits(), 0.0f64.to_bits());
    let state = State::Done.into_data(&context).unwrap();
    assert_eq!(State::from_data(&state, &context).unwrap(), State::Done);
    let AuthorValue::Enum { variant, ty } = state else {
        unreachable!()
    };
    assert_eq!(
        ty,
        PinType::NamedType(derive_type_id(library.namespace, "state").unwrap())
    );
    assert_eq!(
        variant,
        derive_type_variant_id(library.namespace, "state", "done").unwrap()
    );
}
#[test]
fn derive_does_not_trust_changed_metadata_or_over_capacity_values() {
    let mut library = description();
    let TypeDeclarationKind::Struct { fields } = &mut library.types[0].body else {
        unreachable!()
    };
    fields[1].numeric.as_mut().unwrap().value_type = ScalarType::Number;
    let context = DataContext::new(&library).unwrap();
    assert!(sample().into_data(&context).is_err());
    let library = description();
    let context = DataContext::new(&library).unwrap();
    assert!(
        Samples((0..5).map(|_| sample()).collect())
            .into_data(&context)
            .is_err()
    );
}
