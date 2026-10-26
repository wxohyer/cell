#![cfg(feature = "functions")]
//! Actual published builtin registration and dispatch, with independent expectations.
use blueprint::{CompiledLibraryCall, LibraryCallError, NamedValues, Value};
use cell_player::functions::builtin;
use std::collections::BTreeMap;
fn binding(name: &str) -> CompiledLibraryCall {
    let entry = builtin::catalog()
        .iter()
        .find(|entry| {
            entry.library.id == "org.cell.polynomial"
                && entry.reference.identity.function_id == name
        })
        .unwrap();
    CompiledLibraryCall::new(
        entry.reference.clone(),
        &entry.library,
        &entry.reference.identity.contract_digest,
        Default::default(),
    )
    .unwrap()
}
fn invoke(
    name: &str,
    inputs: &[(&str, Value)],
) -> Result<BTreeMap<String, Value>, LibraryCallError> {
    let call = binding(name);
    let arguments: NamedValues = inputs
        .iter()
        .map(|(name, value)| {
            (
                *call
                    .inputs()
                    .iter()
                    .find(|(_, port)| port.key == *name)
                    .unwrap()
                    .0,
                value.clone(),
            )
        })
        .collect();
    Ok(builtin::invoke(builtin::catalog(), &call, arguments)?
        .into_iter()
        .map(|(id, value)| (call.outputs()[&id].key.clone(), value))
        .collect())
}
fn coefficients(a: f64, b: f64, c: f64) -> Vec<(&'static str, Value)> {
    vec![
        ("a", Value::Float(a)),
        ("b", Value::Float(b)),
        ("c", Value::Float(c)),
    ]
}
fn number(result: &BTreeMap<String, Value>, key: &str) -> f64 {
    let Value::Float(value) = result[key] else {
        panic!("{key} must be Number")
    };
    assert!(value.is_finite());
    value
}
#[test]
fn exact_polynomial_catalog_contains_six_input_deterministic_compute_functions() {
    use blueprint_definition::function_library::{
        CallableDeterminism, CallableEffect, CallableKind,
    };
    let mut names: Vec<_> = builtin::catalog()
        .iter()
        .filter(|entry| entry.library.id == "org.cell.polynomial")
        .map(|entry| entry.reference.identity.function_id.as_str())
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            "coefficients",
            "describe",
            "latex",
            "representation",
            "roots",
            "vertex"
        ]
    );
    for name in names {
        let call = binding(name);
        assert_eq!(
            call.spec().determinism,
            CallableDeterminism::InputDeterministic
        );
        assert_eq!(call.spec().effect, CallableEffect::Compute);
        assert_eq!(call.spec().call_kind, CallableKind::Function);
        builtin::authorize(builtin::catalog(), &call).unwrap();
    }
}
#[test]
fn registered_conversion_and_vertex_functions_use_full_precision_and_explicit_invalid_flags() {
    let converted = invoke(
        "coefficients",
        &[
            ("form", Value::Int(1)),
            ("a", Value::Float(-2.)),
            ("p", Value::Float(1.)),
            ("q", Value::Float(8.)),
        ],
    )
    .unwrap();
    assert_eq!(converted["valid"], Value::Bool(true));
    assert_eq!(number(&converted, "b"), 4.);
    assert_eq!(number(&converted, "c"), 6.);
    let mut args = coefficients(1., -2., -3.);
    args.push(("form", Value::Int(2)));
    let roots = invoke("representation", &args).unwrap();
    assert_eq!(roots["valid"], Value::Bool(true));
    assert_eq!(number(&roots, "p"), -1.);
    assert_eq!(number(&roots, "q"), 3.);
    let mut args = coefficients(1., 2., 2.);
    args.push(("form", Value::Int(2)));
    let unavailable = invoke("representation", &args).unwrap();
    assert_eq!(unavailable["valid"], Value::Bool(false));
    number(&unavailable, "p");
    number(&unavailable, "q");
    let vertex = invoke("vertex", &coefficients(-2., 4., 6.)).unwrap();
    assert_eq!(vertex["valid"], Value::Bool(true));
    assert_eq!(number(&vertex, "x"), 1.);
    assert_eq!(number(&vertex, "y"), 8.);
    let linear = invoke("vertex", &coefficients(0., 2., 1.)).unwrap();
    assert_eq!(linear["valid"], Value::Bool(false));
    number(&linear, "x");
    number(&linear, "y");
}
#[test]
fn registered_roots_keep_small_cancellation_prone_roots_and_distinguish_near_tangent_and_degenerate_cases()
 {
    let stable = invoke("roots", &coefficients(1., 1e8, 1.)).unwrap();
    assert_eq!(stable["count"], Value::Int(2));
    assert!((number(&stable, "second") + 1e-8).abs() < 1e-20);
    assert!((number(&stable, "first") + 99999999.99999999).abs() < 1e-6);
    let tiny = invoke("roots", &coefficients(1e-12, 1., 1.)).unwrap();
    assert_eq!(tiny["count"], Value::Int(2));
    assert!((number(&tiny, "second") + 1.000000000001).abs() < 2e-12);
    for (a, b, c, count) in [
        (1., -4., 4., 1),
        (1., 2., 1. - 1e-12, 2),
        (1., 2., 1. + 1e-12, 0),
        (0., 2., 1., 1),
        (0., 0., 3., 0),
        (0., 0., 0., -1),
    ] {
        let result = invoke("roots", &coefficients(a, b, c)).unwrap();
        assert_eq!(result["count"], Value::Int(count));
        number(&result, "first");
        number(&result, "second");
    }
    assert_eq!(
        number(
            &invoke("roots", &coefficients(0., 2., 1.)).unwrap(),
            "first"
        ),
        -0.5
    );
}
#[test]
fn registered_text_outputs_describe_the_same_model_and_reject_nonfinite_or_wrong_typed_inputs() {
    let properties = invoke("describe", &coefficients(1., -2., -3.)).unwrap();
    let Value::Str(text) = &properties["result"] else {
        panic!()
    };
    assert!(text.contains("顶点 (1, -4)"));
    assert!(text.contains("-1") && text.contains('3'));
    let none = invoke("describe", &coefficients(1., 2., 2.)).unwrap();
    let Value::Str(text) = &none["result"] else {
        panic!()
    };
    assert!(text.contains("无实根"));
    for (form, a, p, q, expected) in [
        (0, 1., -2., -3., "y=(1)x^2+(-2)x+(-3)"),
        (1, -2., 1., 8., "y=(-2)(x-(1))^2+(8)"),
        (2, 2., -1., 3., "y=(2)(x-(-1))(x-(3))"),
    ] {
        let result = invoke(
            "latex",
            &[
                ("form", Value::Int(form)),
                ("a", Value::Float(a)),
                ("p", Value::Float(p)),
                ("q", Value::Float(q)),
            ],
        )
        .unwrap();
        let Value::Str(text) = &result["result"] else {
            panic!()
        };
        assert_eq!(text, expected);
        #[cfg(feature = "math-formula")]
        eui::formula::validate_formula_source(text, Default::default()).unwrap();
    }
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(invoke("roots", &coefficients(invalid, 1., 1.)).is_err());
    }
    assert!(
        invoke(
            "latex",
            &[
                ("form", Value::Float(1.)),
                ("a", Value::Float(1.)),
                ("p", Value::Float(1.)),
                ("q", Value::Float(1.))
            ]
        )
        .is_err()
    );
}
