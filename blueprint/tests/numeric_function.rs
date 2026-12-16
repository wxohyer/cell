use blueprint::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::{collections::BTreeMap, sync::Arc};
#[path = "support/numeric_program.rs"]
mod support;
#[test]
fn checked_signature_requires_exact_finite_parameter_snapshot() {
    let f = support::fixture();
    let plan = checked_numeric_function(
        PreparedProgram::prepare(Arc::new(f.program)).unwrap(),
        f.selector,
    )
    .unwrap();
    assert_eq!(plan.parameters(), &[f.parameter]);
    assert!(
        plan.validate_parameters(&BTreeMap::from([(f.parameter, Value::Float(2.))]))
            .is_ok()
    );
    for args in [
        BTreeMap::new(),
        BTreeMap::from([(f.parameter, Value::Float(f64::NAN))]),
        BTreeMap::from([(f.parameter, Value::Bool(true))]),
        BTreeMap::from([
            (f.parameter, Value::Float(2.)),
            (SystemIdGenerator.generate(), Value::Float(3.)),
        ]),
    ] {
        assert!(plan.validate_parameters(&args).is_err());
    }
}
#[test]
fn wrong_signature_and_implicit_state_reads_are_rejected_with_source_identity() {
    let mut f = support::fixture();
    let mut selector = f.selector.clone();
    selector.x = f.selector.y;
    let prepared = PreparedProgram::prepare(Arc::new(f.program.clone())).unwrap();
    assert!(checked_numeric_function(prepared, selector).is_err());
    let location = SourceLocation {
        owner: f.program.owner,
        graph: f.graph,
        node: Some(SystemIdGenerator.generate()),
        pin: None,
        port: None,
    };
    Arc::make_mut(f.program.graphs.get_mut(&f.graph).unwrap()).add_node(Node::new(
        "state",
        NodeKind::GetVariable {
            variable: f.variable,
            ty: ValueType::Float,
        },
    ));
    f.program
        .sources
        .nodes
        .insert((f.graph, "state".into()), location.clone());
    let prepared = PreparedProgram::prepare(Arc::new(f.program)).unwrap();
    let error = checked_numeric_function(prepared, f.selector)
        .err()
        .expect("state reads must not qualify");
    assert_eq!(error.source, Some(location));
}
#[test]
fn recursive_pure_call_graph_is_rejected_before_evaluation() {
    let mut f = support::fixture();
    let entry = f.program.entries[&EntryKey::Function(f.selector.function)].clone();
    Arc::make_mut(f.program.graphs.get_mut(&f.graph).unwrap()).add_node(Node::new(
        "recursive",
        NodeKind::CallFunction {
            export: f.selector.function,
            purity: blueprint_definition::FunctionPurity::Pure,
            inputs: entry
                .inputs
                .iter()
                .map(|p| (p.id.to_string(), p.ty.clone()))
                .collect(),
            outputs: entry
                .outputs
                .iter()
                .map(|p| (p.id.to_string(), p.ty.clone()))
                .collect(),
        },
    ));
    let prepared = PreparedProgram::prepare(Arc::new(f.program)).unwrap();
    assert!(checked_numeric_function(prepared, f.selector).is_err());
}

#[test]
fn scalar_math_expression_is_eligible_for_plot_sampling() {
    let mut f = support::fixture();
    let graph = Arc::make_mut(f.program.graphs.get_mut(&f.graph).unwrap());
    let formula = blueprint_definition::MathExpression::parse("y=ax^2+bx+c").unwrap();
    graph.add_node(Node::new(
        "quadratic",
        NodeKind::MathExpression(Arc::new(formula)),
    ));
    for input in ["a", "b", "c", "x"] {
        graph
            .connect(
                if input == "x" { "x" } else { "a" },
                "out",
                "quadratic",
                input,
            )
            .unwrap();
    }
    let prepared = PreparedProgram::prepare(Arc::new(f.program)).unwrap();
    checked_numeric_function(prepared, f.selector).unwrap();
}
