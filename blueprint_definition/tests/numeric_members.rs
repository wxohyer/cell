#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use blueprint_definition::{
    function_library::{ScalarConstraints, ScalarType, ScalarValue},
    *,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn contract(ty: ScalarType, constraints: ScalarConstraints) -> NumericContract {
    NumericContract {
        value_type: ty,
        constraints,
    }
}
fn record(numeric: Option<NumericContract>) -> (BlueprintDefinition, TypeId, FieldId) {
    let mut ids = SequenceIdGenerator::new(890_000);
    let mut d = BlueprintDefinition::new(ids.generate());
    let ty = ids.generate();
    let field = ids.generate();
    d.types.push(TypeDeclaration {
        id: ty,
        name: "Sample".into(),
        body: TypeDeclarationKind::Struct {
            fields: vec![StructFieldDeclaration {
                id: field,
                name: "gain".into(),
                data_type: PinType::Number,
                numeric,
            }],
        },
    });
    (d, ty, field)
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn absent_numeric_preserves_old_declaration_bytes_and_explicit_null_is_rejected() {
    let (d, _, _) = record(None);
    let value = serde_json::to_value(&d.types[0]).unwrap();
    assert!(value["body"]["fields"][0].get("numeric").is_none());
    assert_eq!(
        serde_json::from_value::<TypeDeclaration>(value.clone()).unwrap(),
        d.types[0]
    );
    let mut bad = value;
    bad["body"]["fields"][0]["numeric"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<TypeDeclaration>(bad).is_err());
    // PinType's existing wire is produced by its owning serializer.
    let array = TypeDeclarationKind::Array {
        element: PinType::Number,
        max_items: 2,
        element_numeric: None,
    };
    let mut value = serde_json::to_value(&array).unwrap();
    assert!(value.get("element_numeric").is_none());
    assert_eq!(
        serde_json::from_value::<TypeDeclarationKind>(value.clone()).unwrap(),
        array
    );
    value["element_numeric"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<TypeDeclarationKind>(value).is_err());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn numeric_objects_are_strict_and_array_tag_cannot_hide_duplicate_contracts() {
    for text in [
        r#"["number32",{"kind":"none"}]"#,
        r#"{"value_type":"number32","constraints":{"kind":"none"},"extra":0}"#,
        r#"{"value_type":"number32","value_type":"number","constraints":{"kind":"none"}}"#,
    ] {
        assert!(
            serde_json::from_str::<NumericContract>(text).is_err(),
            "{text}"
        );
    }
    let array = TypeDeclarationKind::Array {
        element: PinType::Number,
        max_items: 2,
        element_numeric: Some(contract(ScalarType::Number32, ScalarConstraints::None)),
    };
    let text = serde_json::to_string(&array).unwrap();
    assert!(
        serde_json::from_str::<TypeDeclarationKind>(&text.replacen(
            "\"max_items\":2",
            "\"max_items\":2,\"max_items\":3",
            1
        ))
        .is_err()
    );
    assert!(
        serde_json::from_str::<TypeDeclarationKind>(&text.replacen("{", "{\"kind\":\"array\",", 1))
            .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn number32_members_round_before_original_bounds_and_normalize_signed_zero() {
    let n = contract(ScalarType::Number32, ScalarConstraints::None);
    assert_eq!(
        n.normalize(&ScalarValue::Number(0.1)).unwrap(),
        ScalarValue::Number(f64::from(0.1f32))
    );
    let ScalarValue::Number(zero) = n.normalize(&ScalarValue::Number(-0.0)).unwrap() else {
        unreachable!()
    };
    assert_eq!(zero.to_bits(), 0.0f64.to_bits());
    assert!(n.normalize(&ScalarValue::Number(f64::MAX)).is_err());
    let n = contract(
        ScalarType::Number32,
        ScalarConstraints::Number {
            min: Some(0.1),
            max: Some(0.1),
        },
    );
    assert!(n.normalize(&ScalarValue::Number(0.1)).is_err());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn invalid_metadata_is_rejected_even_for_empty_arrays() {
    for numeric in [
        contract(ScalarType::String, ScalarConstraints::None),
        contract(
            ScalarType::Number32,
            ScalarConstraints::Integer {
                min: None,
                max: None,
            },
        ),
        contract(
            ScalarType::Number,
            ScalarConstraints::Number {
                min: Some(f64::NAN),
                max: None,
            },
        ),
    ] {
        let (mut d, _, _) = record(None);
        d.types[0].body = TypeDeclarationKind::Array {
            element: PinType::Number,
            max_items: 2,
            element_numeric: Some(numeric),
        };
        assert!(validate_type_table(&d.types, Default::default()).is_err());
    }
    let n = contract(
        ScalarType::Integer,
        ScalarConstraints::Integer {
            min: Some(0),
            max: Some(255),
        },
    );
    assert!(n.validate_for(PinType::String).is_err());
    assert!(n.normalize(&ScalarValue::Integer(256)).is_err());
    assert_eq!(
        n.normalize(&ScalarValue::Integer(255)).unwrap(),
        ScalarValue::Integer(255)
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn nested_author_values_use_member_contract_and_equality_includes_numeric() {
    let (mut d, ty, field) = record(Some(contract(
        ScalarType::Number32,
        ScalarConstraints::Number {
            min: Some(0.0),
            max: Some(2.0),
        },
    )));
    let value = |v| AuthorValue::Struct {
        ty: PinType::NamedType(ty),
        fields: std::collections::BTreeMap::from([(field, AuthorValue::Number(v))]),
    };
    assert!(
        d.validate_author_value(&value(0.1), PinType::NamedType(ty), Default::default())
            .is_ok()
    );
    assert!(
        d.validate_author_value(&value(3.0), PinType::NamedType(ty), Default::default())
            .is_err()
    );
    let before = d.types.clone();
    let TypeDeclarationKind::Struct { fields } = &mut d.types[0].body else {
        unreachable!()
    };
    fields[0].numeric = None;
    assert!(!library_type_tables_equivalent(&before, &d.types));
    assert!(
        d.validate_author_value(&value(3.0), PinType::NamedType(ty), Default::default())
            .is_ok()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn legal_suggestions_and_author_normalization_preserve_original_on_rejection() {
    let n = contract(
        ScalarType::Number32,
        ScalarConstraints::Number {
            min: Some(0.1),
            max: Some(0.2),
        },
    );
    assert_eq!(
        n.suggested_value().unwrap(),
        ScalarValue::Number(f64::from(0.1f32))
    );
    let impossible = contract(
        ScalarType::Number32,
        ScalarConstraints::Number {
            min: Some(0.1),
            max: Some(0.1),
        },
    );
    assert!(impossible.suggested_value().is_err());
    let positive = contract(
        ScalarType::Integer,
        ScalarConstraints::Integer {
            min: Some(1),
            max: Some(255),
        },
    );
    assert_eq!(positive.suggested_value().unwrap(), ScalarValue::Integer(1));
    let (d, ty, field) = record(Some(n));
    let mut value = AuthorValue::Struct {
        ty: PinType::NamedType(ty),
        fields: std::collections::BTreeMap::from([(field, AuthorValue::Number(0.1))]),
    };
    d.normalize_author_value(&mut value, PinType::NamedType(ty), Default::default())
        .unwrap();
    let AuthorValue::Struct { fields, .. } = &value else {
        unreachable!()
    };
    assert_eq!(fields[&field], AuthorValue::Number(f64::from(0.1f32)));
    let mut invalid = AuthorValue::Struct {
        ty: PinType::NamedType(ty),
        fields: std::collections::BTreeMap::from([(field, AuthorValue::Number(3.0))]),
    };
    let before = invalid.clone();
    assert!(
        d.normalize_author_value(&mut invalid, PinType::NamedType(ty), Default::default())
            .is_err()
    );
    assert_eq!(before, invalid);
}
