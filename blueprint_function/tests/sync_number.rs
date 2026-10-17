use cell_blueprint_function::sync_number::*;
#[test]
fn closed_ir_rejects_nonfinite_unbalanced_and_excessive_expressions() {
    for operations in [
        vec![],
        vec![SyncNumberOp::Add],
        vec![SyncNumberOp::Constant(f64::NAN)],
        vec![SyncNumberOp::Input; 65],
        vec![SyncNumberOp::Input, SyncNumberOp::Input],
    ] {
        assert!(SyncNumberProgram::new(operations).is_err());
    }
    let program = SyncNumberProgram::new(vec![
        SyncNumberOp::Input,
        SyncNumberOp::Constant(2.0),
        SyncNumberOp::Multiply,
        SyncNumberOp::Constant(1.0),
        SyncNumberOp::Add,
    ])
    .unwrap();
    assert_eq!(program.evaluate(3.0).unwrap(), 7.0);
    assert!(program.evaluate(f64::INFINITY).is_err());
}
#[cfg(feature = "macros")]
#[test]
fn macro_generates_the_actual_closed_ir_and_normalizes_negative_zero() {
    let program =
        cell_blueprint_function::blueprint_sync_number!(|value| (value * 2.0 + 1.0).abs().min(8.0))
            .unwrap();
    assert_eq!(program.evaluate(-3.0).unwrap(), 5.0);
    let zero = cell_blueprint_function::blueprint_sync_number!(|value| -value)
        .unwrap()
        .evaluate(0.0)
        .unwrap();
    assert_eq!(zero.to_bits(), 0.0f64.to_bits());
}

#[test]
fn nan_intermediate_cannot_be_hidden_by_min_or_max() {
    for operation in [SyncNumberOp::Min, SyncNumberOp::Max] {
        for nan_first in [false, true] {
            let mut operations = vec![
                SyncNumberOp::Input,
                SyncNumberOp::Input,
                SyncNumberOp::Divide,
            ];
            if nan_first {
                operations.push(SyncNumberOp::Constant(1.));
            } else {
                operations.insert(0, SyncNumberOp::Constant(1.));
            }
            operations.push(operation);
            let program = SyncNumberProgram::new(operations).unwrap();
            assert_eq!(
                program.evaluate(0.).unwrap_err().kind(),
                cell_blueprint_function::NodeErrorKind::InvalidInput
            );
            assert_eq!(program.evaluate(2.).unwrap(), 1.);
        }
    }
}

#[test]
fn number_abi_normalizes_input_zero_without_normalizing_constants() {
    let program = SyncNumberProgram::new(vec![
        SyncNumberOp::Constant(1.),
        SyncNumberOp::Input,
        SyncNumberOp::Divide,
        SyncNumberOp::Constant(1.),
        SyncNumberOp::Min,
    ])
    .unwrap();
    assert_eq!(program.evaluate(0.).unwrap(), 1.);
    assert_eq!(program.evaluate(-0.).unwrap(), 1.);
    let constant = SyncNumberProgram::new(vec![
        SyncNumberOp::Constant(1.),
        SyncNumberOp::Constant(-0.),
        SyncNumberOp::Divide,
        SyncNumberOp::Constant(1.),
        SyncNumberOp::Min,
    ])
    .unwrap();
    assert!(
        constant.evaluate(0.).is_err(),
        "constant -0 must retain its sign before division"
    );
}
