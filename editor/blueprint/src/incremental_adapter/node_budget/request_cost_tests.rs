//! Both operations reserve the same native request layout before validation.
use super::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::SemanticName;

fn request(value: SemanticValue) -> SemanticActionRequest {
    let mut ids = SequenceIdGenerator::new(1);
    SemanticActionRequest {
        request_id: ids.generate(),
        target: SemanticRef::persistent("test.target".parse().unwrap(), ids.next_raw()),
        operation: "test.cost".parse().unwrap(),
        arguments: [("test.arg".parse().unwrap(), value)].into(),
        expected_revision: None,
        dry_run: false,
    }
}

#[test]
fn nested_request_charges_keys_references_and_container_storage() {
    let mut ids = SequenceIdGenerator::new(10);
    let reference = SemanticRef::runtime("test.item".parse().unwrap(), ids.generate(), "local");
    let values = vec![
        SemanticValue::Null,
        SemanticValue::Bool(false),
        SemanticValue::Integer(2),
        SemanticValue::Number(1.5),
        SemanticValue::Text("文本".into()),
        SemanticValue::Reference(Box::new(reference)),
    ];
    let req = request(SemanticValue::Object(
        [("test.key".parse().unwrap(), SemanticValue::List(values))].into(),
    ));
    let value = size_of::<SemanticValue>() as u64;
    let tree = cost_math::btree_node_bytes::<SemanticName, SemanticValue>();
    let expected = size_of::<SemanticActionRequest>() as u64
        + 256
        + 2 * (size_of::<SemanticRef>() as u64 + 128)
        + [
            "test.target",
            "test.cost",
            "test.arg",
            "test.key",
            "文本",
            "test.item",
            "local",
        ]
        .iter()
        .map(|s| s.len() as u64 + 64)
        .sum::<u64>()
        + 2 * tree
        + 8 * (value + 64)
        + 256
        + 6 * value;
    assert_eq!(node_delete_budget::request_native(&req), Ok(expected));
    assert_eq!(pin_shape_budget::request_native(&req), Ok(expected));
}

#[test]
fn request_depth_counts_edges_from_each_argument_and_preserves_diagnostics() {
    let mut value = SemanticValue::Null;
    for _ in 0..32 {
        value = SemanticValue::Object(
            [(
                "test.child".parse().unwrap(),
                SemanticValue::List(vec![value]),
            )]
            .into(),
        );
    }
    let mut req = request(value);
    let bytes = node_delete_budget::request_native(&req).unwrap();
    assert_eq!(pin_shape_budget::request_native(&req), Ok(bytes));
    let value = req.arguments.get_mut("test.arg").unwrap();
    let previous = std::mem::replace(value, SemanticValue::Null);
    *value = SemanticValue::List(vec![previous]);
    assert_eq!(
        node_delete_budget::request_native(&req),
        Err(invalid("delete request depth"))
    );
    assert_eq!(
        pin_shape_budget::request_native(&req),
        Err(invalid("PinShape request depth"))
    );
}
