//! Independent exact Slot byte oracle and immutable-map atomicity.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Local {
    node: CellId,
}
fn key(v: &Local) -> CellId {
    v.node
}
fn fixture() -> (AttachmentWorking<Local>, SequenceIdGenerator) {
    let mut ids = SequenceIdGenerator::new(0x3dc90c);
    let owner = ids.generate();
    let slot = ids.generate();
    let definition = ids.generate();
    let resource = Resource {
        asset: ids.generate(),
        expected_kind: None,
        pinned_revision: None,
    };
    (
        AttachmentWorking::from_shared(
            owner,
            slot,
            resource,
            definition,
            BehaviorSlot::default(),
            key,
        )
        .unwrap(),
        ids,
    )
}
fn oracle(w: &AttachmentWorking<Local>) {
    let slot = w.materialize().slot;
    let raw = serde_json::to_string_pretty(&slot).unwrap();
    let full =
        serde_json::to_vec_pretty(&serde_json::json!({"attachment":w.materialize()})).unwrap();
    let marker = b"\"slot\": ";
    let start = full
        .windows(marker.len())
        .position(|v| v == marker)
        .unwrap()
        + marker.len();
    let mut stream =
        serde_json::Deserializer::from_slice(&full[start..]).into_iter::<serde_json::Value>();
    let actual = stream.next().unwrap().unwrap();
    assert_eq!(actual, serde_json::to_value(slot).unwrap());
    assert_eq!(
        w.slot_exact_bytes(),
        stream.byte_offset() as u64,
        "real four-space attachment.slot JSON fragment"
    );
    assert_eq!(
        w.slot_exact_bytes(),
        (raw.len() + 4 * raw.bytes().filter(|&b| b == b'\n').count()) as u64
    );
}
#[test]
fn slot_exact_bytes_track_empty_single_multi_update_and_full_inverse() {
    let (base, mut ids) = fixture();
    oracle(&base);
    let target = Local {
        node: ids.generate::<db::AssetId>().into_raw(),
    };
    let mut root = base.clone();
    let mut effects = vec![];
    let vars: [VariableId; 2] = [ids.generate(), ids.generate()];
    let bindings: [BindingId; 2] = [ids.generate(), ids.generate()];
    for i in 0..2 {
        let effect = root.slot_effect(vec![
            SlotEdit::Initial {
                id: vars[i],
                before: None,
                after: Some(AuthorValue::Number(if i == 0 { -0.0 } else { 2.0 })),
            },
            SlotEdit::Target {
                id: bindings[i],
                before: None,
                after: Some(target),
            },
            SlotEdit::Resource {
                id: bindings[i],
                before: None,
                after: Some(Resource {
                    asset: ids.generate(),
                    expected_kind: None,
                    pinned_revision: None,
                }),
            },
        ]);
        root = root.apply_slot_effect(&effect, false).unwrap();
        oracle(&root);
        effects.push(effect);
    }
    assert_eq!(root.bindings_for_target(target.node).count(), 2);
    let nested = AuthorValue::Array {
        ty: blueprint_definition::PinType::String,
        items: vec![AuthorValue::String("中文\"quoted\"\nline\\".into())],
    };
    let update = root.slot_effect(vec![SlotEdit::Initial {
        id: vars[0],
        before: Some(AuthorValue::Number(-0.0)),
        after: Some(nested),
    }]);
    let edited = root.apply_slot_effect(&update, false).unwrap();
    oracle(&edited);
    let restored = edited.apply_slot_effect(&update, true).unwrap();
    oracle(&restored);
    assert_eq!(
        serde_json::to_vec(&restored.materialize()).unwrap(),
        serde_json::to_vec(&root.materialize()).unwrap()
    );
    for effect in effects.iter().rev() {
        root = root.apply_slot_effect(effect, true).unwrap();
        oracle(&root);
    }
    assert_eq!(
        serde_json::to_vec(&root.materialize()).unwrap(),
        serde_json::to_vec(&base.materialize()).unwrap()
    );
}
#[test]
fn slot_reverse_target_index_retires_every_alias_and_restores_same_identity() {
    let (base, mut ids) = fixture();
    let node = Local {
        node: ids.generate::<db::AssetId>().into_raw(),
    };
    let one = ids.generate();
    let two = ids.generate();
    let birth = base.slot_effect(vec![
        SlotEdit::Target {
            id: one,
            before: None,
            after: Some(node),
        },
        SlotEdit::Target {
            id: two,
            before: None,
            after: Some(node),
        },
    ]);
    let root = base.apply_slot_effect(&birth, false).unwrap();
    oracle(&root);
    let changes = root.retire_targets([node.node]).unwrap();
    assert_eq!(changes.len(), 2);
    let retirement = root.slot_effect(changes);
    let gone = root.apply_slot_effect(&retirement, false).unwrap();
    oracle(&gone);
    assert_eq!(gone.bindings_for_target(node.node).count(), 0);
    let restored = gone.apply_slot_effect(&retirement, true).unwrap();
    oracle(&restored);
    assert_eq!(
        restored
            .bindings_for_target(node.node)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([one, two])
    );
    assert_eq!(
        serde_json::to_vec(&restored.materialize()).unwrap(),
        serde_json::to_vec(&root.materialize()).unwrap()
    );
}
#[test]
fn slot_stale_signed_zero_duplicate_and_wrong_envelope_reject_atomically() {
    let (base, mut ids) = fixture();
    let var = ids.generate();
    let effect = base.slot_effect(vec![SlotEdit::Initial {
        id: var,
        before: None,
        after: Some(AuthorValue::Number(-0.0)),
    }]);
    let root = base.apply_slot_effect(&effect, false).unwrap();
    let original = serde_json::to_vec(&root.materialize()).unwrap();
    let stale = root.slot_effect(vec![SlotEdit::Initial {
        id: var,
        before: Some(AuthorValue::Number(0.0)),
        after: Some(AuthorValue::Number(3.0)),
    }]);
    assert!(root.apply_slot_effect(&stale, false).is_err());
    let edit = SlotEdit::Initial {
        id: var,
        before: Some(AuthorValue::Number(-0.0)),
        after: Some(AuthorValue::Number(3.0)),
    };
    let duplicate = root.slot_effect(vec![edit.clone(), edit]);
    assert!(root.apply_slot_effect(&duplicate, false).is_err());
    for field in ["owner", "slot", "definition"] {
        let mut wrong = serde_json::to_value(&effect).unwrap();
        wrong[field] = match field {
            "owner" => serde_json::to_value(ids.generate::<db::AssetId>()).unwrap(),
            "slot" => serde_json::to_value(ids.generate::<BehaviorSlotId>()).unwrap(),
            _ => serde_json::to_value(ids.generate::<DefinitionId>()).unwrap(),
        };
        let wrong: SlotEffect<Local> = serde_json::from_value(wrong).unwrap();
        assert!(base.apply_slot_effect(&wrong, false).is_err());
    }
    assert_eq!(serde_json::to_vec(&root.materialize()).unwrap(), original);
    oracle(&root);
    oracle(&base);
}
