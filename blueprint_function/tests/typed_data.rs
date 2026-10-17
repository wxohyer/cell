use blueprint_definition::{AuthorValue, PinType};
use cell_blueprint_function::{typed::*, *};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering},
};
static CALLS: AtomicUsize = AtomicUsize::new(0);
static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[derive(Debug, PartialEq)]
struct Sample {
    count: u8,
    gain: f32,
    tint: Color,
    position: Vector,
}
impl BlueprintData for Sample {
    const DATA_TYPE: StaticDataType = StaticDataType::Named("sample");
    const DECLARATION: Option<StaticTypeDeclaration> = Some(StaticTypeDeclaration {
        key: "sample",
        name: "Sample",
        body: StaticTypeBody::Record(&[
            StaticMember {
                key: "count",
                name: "count",
                data_type: <u8 as BlueprintData>::DATA_TYPE,
                constraints: StaticConstraints::None,
                integer_bounds: <u8 as BlueprintData>::INTEGER_BOUNDS,
            },
            StaticMember {
                key: "gain",
                name: "gain",
                data_type: <f32 as BlueprintData>::DATA_TYPE,
                constraints: StaticConstraints::Number {
                    min: Some(0.0),
                    max: Some(2.0),
                },
                integer_bounds: None,
            },
            StaticMember {
                key: "tint",
                name: "tint",
                data_type: Color::DATA_TYPE,
                constraints: StaticConstraints::None,
                integer_bounds: None,
            },
            StaticMember {
                key: "position",
                name: "position",
                data_type: Vector::DATA_TYPE,
                constraints: StaticConstraints::None,
                integer_bounds: None,
            },
        ]),
    });
    fn from_data(value: &DataValue, context: &DataContext<'_>) -> NodeResult<Self> {
        Ok(Self {
            count: u8::from_data(context.record_field(value, "sample", "count")?, context)?,
            gain: f32::from_data(context.record_field(value, "sample", "gain")?, context)?,
            tint: Color::from_data(context.record_field(value, "sample", "tint")?, context)?,
            position: Vector::from_data(
                context.record_field(value, "sample", "position")?,
                context,
            )?,
        })
    }
    fn into_data(self, context: &DataContext<'_>) -> NodeResult<DataValue> {
        context.record(
            "sample",
            vec![
                ("count", self.count.into_data(context)?),
                ("gain", self.gain.into_data(context)?),
                ("tint", self.tint.into_data(context)?),
                ("position", self.position.into_data(context)?),
            ],
        )
    }
}
fn transform(mut sample: Sample) -> Sample {
    sample.count += 1;
    sample.gain *= 2.0;
    sample
}
fn invoke(
    inputs: &cell_blueprint_function::typed::PreparedInputs<'_>,
) -> NodeResult<cell_blueprint_function::typed::OwnedOutputs> {
    let sample = inputs.get::<Sample>("sample")?;
    CALLS.fetch_add(1, Ordering::SeqCst);
    let result = transform(sample).into_data(inputs.context())?;
    Ok(cell_blueprint_function::typed::OwnedOutputs::from_values(
        BTreeMap::from([("result".into(), result)]),
    ))
}
fn library() -> NativeLibrary {
    let namespace = "51419c36-9808-45d2-a76d-83bfda45b3d5".parse().unwrap();
    let declaration = Sample::DECLARATION.unwrap().resolve(namespace).unwrap();
    let mut spec: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let mut function = spec.functions.remove(0);
    function.inputs = vec![CallablePortSpec {
        key: "sample".into(),
        name: "sample".into(),
        value_type: ScalarType::Named(declaration.id),
        default: None,
        constraints: ScalarConstraints::None,
    }];
    function.outputs = vec![CallablePortSpec {
        key: "result".into(),
        name: "result".into(),
        value_type: ScalarType::Named(declaration.id),
        default: None,
        constraints: ScalarConstraints::None,
    }];
    function.parameters.clear();
    NativeLibrary::new_typed(
        LibraryIdentity {
            id: "test.typed".into(),
            namespace,
            version: "1.0.0".into(),
        },
        "Typed".into(),
        String::new(),
        vec![declaration],
        vec![NativeCallable::new(
            function,
            NativeInvoker::TypedCompute(invoke),
        )],
        "typed-1".into(),
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
fn value(context: &DataContext<'_>, count: i64, gain: f64) -> DataValue {
    AuthorValue::Struct {
        ty: PinType::NamedType(context.type_id("sample").unwrap()),
        fields: BTreeMap::from([
            (
                context.field_id("sample", "count").unwrap(),
                AuthorValue::Integer(count),
            ),
            (
                context.field_id("sample", "gain").unwrap(),
                AuthorValue::Number(gain),
            ),
            (
                context.field_id("sample", "tint").unwrap(),
                AuthorValue::Color([-0.0, 0.1, 1.0, 1.0]),
            ),
            (
                context.field_id("sample", "position").unwrap(),
                AuthorValue::Vector([-0.0, 0.1, 1.0]),
            ),
        ]),
    }
}
#[test]
fn typed_native_uses_actual_member_contract_and_matches_ordinary_rust() {
    let _guard = TEST_LOCK.lock().unwrap();
    let library = library();
    let context = DataContext::new(library.spec()).unwrap();
    let reference = library.exact_ref("lerp").unwrap();
    let output = library
        .invoke_typed_exact(
            &reference,
            cell_blueprint_function::typed::CallArguments {
                inputs: BTreeMap::from([("sample".into(), value(&context, 7, 0.1))]),
                parameters: BTreeMap::new(),
            },
            DataLimits::default(),
        )
        .unwrap();
    let actual = Sample::from_data(&output.values()["result"], &context).unwrap();
    assert_eq!(
        actual,
        transform(Sample {
            count: 7,
            gain: 0.1,
            tint: Color([0.0, 0.1, 1.0, 1.0]),
            position: Vector([0.0, 0.1, 1.0])
        })
    );
    assert_eq!(actual.tint.0[0].to_bits(), 0.0f32.to_bits());
    assert_eq!(actual.position.0[0].to_bits(), 0.0f64.to_bits());
    assert!(
        library
            .invoke_exact(
                &reference,
                cell_blueprint_function::CallArguments::default(),
                NativeCallContext::None,
                InvocationLimits::default()
            )
            .is_err()
    );
}
#[test]
fn typed_invalid_member_and_wrong_identity_are_rejected_before_business() {
    let _guard = TEST_LOCK.lock().unwrap();
    let library = library();
    let context = DataContext::new(library.spec()).unwrap();
    let reference = library.exact_ref("lerp").unwrap();
    let before = CALLS.load(Ordering::SeqCst);
    for input in [value(&context, 256, 0.1), value(&context, 7, f64::MAX)] {
        assert!(
            library
                .invoke_typed_exact(
                    &reference,
                    cell_blueprint_function::typed::CallArguments {
                        inputs: BTreeMap::from([("sample".into(), input)]),
                        parameters: BTreeMap::new()
                    },
                    DataLimits::default()
                )
                .is_err()
        );
    }
    let mut wrong = reference;
    wrong.identity.contract_digest = format!("sha256:{}", "0".repeat(64));
    assert!(
        library
            .invoke_typed_exact(&wrong, Default::default(), DataLimits::default())
            .is_err()
    );
    assert_eq!(CALLS.load(Ordering::SeqCst), before);
}
#[test]
fn typed_manual_invalid_metadata_returns_error_instead_of_panicking_and_preserves_legacy_raw() {
    let _guard = TEST_LOCK.lock().unwrap();
    let invalid = StaticTypeDeclaration {
        key: "bad",
        name: "Bad",
        body: StaticTypeBody::List {
            element: <u8 as BlueprintData>::DATA_TYPE,
            max_items: 2,
            constraints: StaticConstraints::Integer {
                min: Some(300),
                max: None,
            },
            integer_bounds: Some((0, 255)),
        },
    };
    assert!(
        invalid
            .resolve("51419c36-9808-45d2-a76d-83bfda45b3d5".parse().unwrap())
            .is_err()
    );
    let library = library();
    let context = DataContext::new(library.spec()).unwrap();
    let mut value = value(&context, 7, 0.1);
    let AuthorValue::Struct { fields, .. } = &mut value else {
        unreachable!()
    };
    fields.insert(
        context.field_id("sample", "tint").unwrap(),
        AuthorValue::Color([f32::INFINITY, 0.0, 0.0, 0.0]),
    );
    let before = value.clone();
    assert!(context.normalize(&mut value, Sample::DATA_TYPE).is_err());
    assert_eq!(value, before);
}
struct ConversionProbe;
static CONVERSIONS: AtomicUsize = AtomicUsize::new(0);
impl BlueprintDataOutputs for ConversionProbe {
    const TYPES: &'static [StaticDataType] = &[StaticDataType::Primitive(ScalarType::Integer)];
    const INTEGER_BOUNDS: &'static [Option<(i64, i64)>] = &[None];
    fn into_data_values(self, _: &DataContext<'_>) -> NodeResult<Vec<DataValue>> {
        CONVERSIONS.fetch_add(1, Ordering::SeqCst);
        Ok(vec![DataValue::Integer(1)])
    }
}
#[test]
fn typed_output_key_inventory_is_checked_before_any_conversion_or_key_copy() {
    let _guard = TEST_LOCK.lock().unwrap();
    let library = library();
    let context = DataContext::new(library.spec()).unwrap();
    let before = CONVERSIONS.load(Ordering::SeqCst);
    assert!(
        cell_blueprint_function::typed::OwnedOutputs::from_return(ConversionProbe, &[], &context)
            .is_err()
    );
    let long = "x".repeat(1024);
    assert!(
        cell_blueprint_function::typed::OwnedOutputs::from_return(
            ConversionProbe,
            &[&long],
            &context
        )
        .is_err()
    );
    assert_eq!(CONVERSIONS.load(Ordering::SeqCst), before);
    let output = cell_blueprint_function::typed::OwnedOutputs::from_return(
        ConversionProbe,
        &["result"],
        &context,
    )
    .unwrap();
    assert_eq!(output.values()["result"], DataValue::Integer(1));
}
#[test]
fn typed_metadata_and_decode_credit_are_admitted_before_rust_business() {
    let _guard = TEST_LOCK.lock().unwrap();
    let library = library();
    let context = DataContext::new(library.spec()).unwrap();
    let reference = library.exact_ref("lerp").unwrap();
    let before = CALLS.load(Ordering::SeqCst);
    let error = library
        .invoke_typed_exact(
            &reference,
            cell_blueprint_function::typed::CallArguments {
                inputs: BTreeMap::from([("sample".into(), value(&context, 7, 0.1))]),
                parameters: BTreeMap::new(),
            },
            DataLimits {
                total_bytes: 2048,
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::BudgetExceeded);
    assert_eq!(CALLS.load(Ordering::SeqCst), before);
}
