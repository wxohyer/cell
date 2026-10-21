#![cfg(feature = "functions")]
use blueprint::*;
use blueprint_definition::function_library::{
    CallableDeterminism, CallableEffect, CallableKind, ScalarType,
};
use cell_player::functions::builtin;
use std::collections::BTreeMap;
#[path = "../examples/numeric_plot_probe.rs"]
mod probe;
fn binding(function: &str) -> CompiledLibraryCall {
    let e = builtin::catalog()
        .iter()
        .find(|e| e.library.id == "org.cell.math" && e.reference.identity.function_id == function)
        .unwrap();
    CompiledLibraryCall::new(
        e.reference.clone(),
        &e.library,
        &e.reference.identity.contract_digest,
        Default::default(),
    )
    .unwrap()
}
fn call(name: &str, inputs: &[(&str, f64)]) -> Result<BTreeMap<String, Value>, LibraryCallError> {
    let b = binding(name);
    let args = inputs
        .iter()
        .map(|(key, value)| {
            (
                *b.inputs().iter().find(|(_, p)| p.key == *key).unwrap().0,
                Value::Float(*value),
            )
        })
        .collect();
    let result = builtin::invoke(builtin::catalog(), &b, args)?;
    Ok(result
        .into_iter()
        .map(|(id, v)| (b.outputs()[&id].key.clone(), v))
        .collect())
}
fn number(v: &BTreeMap<String, Value>) -> f64 {
    match v["result"] {
        Value::Float(x) => x,
        _ => panic!("not a Number result"),
    }
}
#[test]
fn registered_math_uses_deterministic_scalar_function_contracts() {
    let entries: Vec<_> = builtin::catalog()
        .iter()
        .filter(|e| e.library.id == "org.cell.math")
        .collect();
    assert!(entries.len() >= 18);
    for e in entries {
        let b = binding(&e.reference.identity.function_id);
        assert_eq!(b.spec().effect, CallableEffect::Compute);
        assert_eq!(
            b.spec().determinism,
            CallableDeterminism::InputDeterministic
        );
        assert_eq!(b.spec().call_kind, CallableKind::Function);
        assert!(
            b.spec()
                .inputs
                .iter()
                .chain(&b.spec().outputs)
                .all(|p| matches!(p.value_type, ScalarType::Number | ScalarType::Boolean))
        );
    }
}
#[test]
fn real_builtin_math_matches_radian_exponential_and_integer_rounding_semantics() {
    for (name, input, expected) in [
        ("sin", std::f64::consts::FRAC_PI_2, 1.),
        ("cos", std::f64::consts::PI, -1.),
        ("exp", 1., std::f64::consts::E),
        ("floor", -1.2, -2.),
        ("ceil", -1.2, -1.),
        ("degrees_to_radians", 180., std::f64::consts::PI),
    ] {
        let actual = number(&call(name, &[("value", input)]).unwrap());
        assert!((actual - expected).abs() < 1e-12, "{name}: {actual}");
    }
    assert_eq!(
        number(&call("pow", &[("base", -2.), ("exponent", 3.)]).unwrap()),
        -8.
    );
}
#[test]
fn domain_failures_are_business_errors_but_try_variants_return_finite_false_placeholders() {
    for (strict, safe, input) in [("sqrt", "try_sqrt", -1.), ("exp", "try_exp", 710.)] {
        assert_eq!(
            call(strict, &[("value", input)]).unwrap_err().kind,
            LibraryCallErrorKind::Business
        );
        let result = call(safe, &[("value", input)]).unwrap();
        assert_eq!(result["valid"], Value::Bool(false));
        assert!(number(&result).is_finite());
    }
    for result in [
        call("try_pow", &[("base", -2.), ("exponent", 0.5)]).unwrap(),
        call("try_divide", &[("lhs", 1.), ("rhs", 0.)]).unwrap(),
        call("try_log", &[("value", -1.), ("base", 2.)]).unwrap(),
    ] {
        assert_eq!(result["valid"], Value::Bool(false));
        assert!(number(&result).is_finite());
    }
}
#[test]
fn author_definitions_compile_and_execute_actual_numeric_vm_batches() {
    for (kind, expected) in [
        ("sin", vec![-1_f64.sin(), 0., 1_f64.sin()]),
        ("exp", vec![(-1_f64).exp(), 1., 1_f64.exp()]),
        ("piecewise", vec![-2., 2., 2.]),
    ] {
        let result = probe::evaluate(kind, vec![-1., 0., 1.], Default::default()).unwrap();
        assert_eq!(result.samples.len(), 3);
        for (sample, expected) in result.samples.iter().zip(expected) {
            assert!(sample.valid);
            assert!(
                (sample.y - expected).abs() < 1e-12,
                "{kind} x={} y={} expected={expected}",
                sample.x,
                sample.y
            );
        }
    }
    let reciprocal = probe::evaluate("reciprocal", vec![-1., 0., 1.], Default::default()).unwrap();
    assert_eq!(
        reciprocal
            .samples
            .iter()
            .map(|s| (s.y, s.valid))
            .collect::<Vec<_>>(),
        vec![(-1., true), (0., false), (1., true)]
    );
}
#[test]
fn non_scalar_builtin_functions_cannot_gain_numeric_qualification() {
    #[path = "../../blueprint/tests/support/numeric_program.rs"]
    mod fixture;
    let mut f = fixture::fixture();
    let e = builtin::catalog()
        .iter()
        .find(|e| {
            e.library.id == "org.cell.standard" && e.reference.identity.function_id == "concat"
        })
        .unwrap();
    let b = std::sync::Arc::new(
        CompiledLibraryCall::new(
            e.reference.clone(),
            &e.library,
            &e.reference.identity.contract_digest,
            Default::default(),
        )
        .unwrap(),
    );
    std::sync::Arc::make_mut(f.program.graphs.get_mut(&f.graph).unwrap()).add_node(Node::new(
        "text",
        NodeKind::LibraryFunction { call: b.clone() },
    ));
    f.program.required_library_calls.push(b);
    let prepared = PreparedProgram::prepare(std::sync::Arc::new(f.program)).unwrap();
    assert!(checked_numeric_function(prepared, f.selector).is_err());
}

#[test]
fn actual_vm_business_fault_keeps_author_source_and_never_becomes_a_gap() {
    use cell_runtime::{NumericBatchLimits, RuntimeErrorKind};
    let (mut run, instance, plan, provenance) = probe::session("exp").unwrap();
    let job = run
        .begin_numeric_batch(
            instance,
            plan,
            Default::default(),
            vec![710.],
            NumericBatchLimits::default(),
        )
        .unwrap();
    let mut failure = None;
    for _ in 0..1000 {
        match run.take_numeric_batch_result(job) {
            Err(error) => {
                failure = Some(error);
                break;
            }
            Ok(Some(_)) => panic!("strict VM fault was forged into a valid sample or gap"),
            Ok(None) => {
                run.tick(std::time::Duration::ZERO, &mut probe::BuiltinHost)
                    .unwrap();
            }
        }
    }
    let error = failure.expect("fault must be delivered reliably");
    assert_eq!(error.kind, RuntimeErrorKind::Host);
    assert_eq!(
        error.library_error.as_ref().unwrap().kind,
        LibraryCallErrorKind::Business
    );
    assert_eq!(error.source.as_ref().unwrap().node, provenance.1);
    assert!(provenance.1.is_some());
}
