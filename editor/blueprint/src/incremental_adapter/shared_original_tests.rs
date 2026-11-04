use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectDomainPreparationBudget};

#[derive(Default)]
struct PreparationBudget {
    work: u64,
    stage: u64,
    resident: u64,
}
impl ProjectDomainPreparationBudget for PreparationBudget {
    fn reserve(&mut self, work: u64, stage: u64, resident: u64) -> Result<(), ProjectCommandError> {
        self.work = self.work.checked_add(work).unwrap();
        self.stage = self.stage.checked_add(stage).unwrap();
        self.resident = self.resident.checked_add(resident).unwrap();
        Ok(())
    }
}
fn fixture() -> (
    BlueprintProjectAdapter,
    AssetId,
    GraphTarget,
    NodeId,
    Vec<u8>,
) {
    let mut ids = SequenceIdGenerator::new(0x5a4e_d100);
    let asset = ids.generate();
    let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = document.main_graph;
    let definition = document.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let node = ids.generate();
    definition
        .graphs
        .iter_mut()
        .find(|value| value.id == graph)
        .unwrap()
        .data
        .push_node(NodeData::new(node, NodeTemplate::Float), [24., 32.]);
    // 有效非规范空白必须在未修改及 Undo 后逐字保留。
    let mut bytes = b" \n".to_vec();
    bytes.extend(serde_json::to_vec(&document).unwrap());
    bytes.extend_from_slice(b"\n ");
    let bytes = bytes.into_boxed_slice().into_vec();
    let adapter = BlueprintProjectAdapter::new();
    let mut budget = PreparationBudget::default();
    adapter.prepare_environment(&mut budget).unwrap();
    assert!(budget.work > 0 && budget.stage > 0);
    (adapter, asset, target, node, bytes)
}
fn state(body: &Arc<dyn ProjectDomainWorkingState>) -> &Working {
    body.as_any().unwrap().downcast_ref().unwrap()
}

#[test]
fn shared_original_preserves_exact_encode_edit_and_undo() {
    let (adapter, asset, graph, node, bytes) = fixture();
    assert_eq!(bytes.capacity(), bytes.len());
    let source = Arc::new(bytes);
    let pointer = source.as_ptr();
    let owned = adapter
        .open_working_state(asset, source.as_slice())
        .unwrap()
        .unwrap();
    let shared = adapter
        .open_working_state_shared(asset, source.clone())
        .unwrap()
        .unwrap();
    let OriginalBytes::Shared(retained) = &state(&shared).base.original else {
        panic!("shared opener must retain the source allocation");
    };
    assert!(Arc::ptr_eq(retained, &source));
    assert_eq!(retained.as_ptr(), pointer);
    assert!(matches!(
        &state(&owned).base.original,
        OriginalBytes::Owned(_)
    ));
    assert_ne!(state(&owned).base.original.as_vec().as_ptr(), pointer);
    assert_eq!(shared.encode(), *source);
    assert_eq!(owned.encode(), *source);
    assert_eq!(
        shared.encoded_size_upper_bound(),
        owned.encoded_size_upper_bound()
    );
    assert_eq!(
        state(&shared).base.retained_native - state(&owned).base.retained_native,
        OriginalBytes::shared_allocation_upper(),
    );
    let request = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), graph, node),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.title".into()),
            ),
            (
                name("blueprint.property_value"),
                SemanticValue::Text("shared source edited".into()),
            ),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let a = owned.prepare_action(asset, 0, &request).unwrap().unwrap();
    let b = shared.prepare_action(asset, 0, &request).unwrap().unwrap();
    assert_eq!(
        serde_json::to_vec(&a.delta).unwrap(),
        serde_json::to_vec(&b.delta).unwrap()
    );
    assert_eq!(
        serde_json::to_vec(&a.diff).unwrap(),
        serde_json::to_vec(&b.diff).unwrap()
    );
    assert_eq!(
        serde_json::to_vec(&a.reverse_diff).unwrap(),
        serde_json::to_vec(&b.reverse_diff).unwrap()
    );
    let owned_after = owned.transition(&a.delta, false).unwrap();
    let shared_after = shared.transition(&b.delta, false).unwrap();
    assert_eq!(owned_after.encode(), shared_after.encode());
    assert_ne!(shared_after.encode(), *source);
    assert!(Arc::ptr_eq(
        &state(&shared).base,
        &state(&shared_after).base
    ));
    let restored = shared_after.transition(&b.delta, true).unwrap();
    assert_eq!(restored.encode(), *source);
    assert_eq!(shared.encode(), *source);

    let mut returned = shared.encode();
    returned[0] = b'#';
    assert_eq!(shared.encode(), *source);
    let mut caller = source.clone();
    Arc::make_mut(&mut caller)[0] = b'#';
    assert_ne!(caller.as_ptr(), pointer);
    assert_eq!(shared.encode(), *source);
}

#[test]
fn shared_original_spare_capacity_falls_back_to_owned_bytes() {
    let (adapter, asset, _, _, mut bytes) = fixture();
    bytes.reserve(4096);
    assert!(bytes.capacity() > bytes.len());
    let source = Arc::new(bytes);
    let shared = adapter
        .open_working_state_shared(asset, source.clone())
        .unwrap()
        .unwrap();
    let OriginalBytes::Owned(retained) = &state(&shared).base.original else {
        panic!("oversized source capacity must not enter shared retention");
    };
    assert_ne!(retained.as_ptr(), source.as_ptr());
    assert_eq!(retained, source.as_ref());
    assert_eq!(shared.encode(), *source);
    let owned = adapter
        .open_working_state(asset, source.as_slice())
        .unwrap()
        .unwrap();
    assert_eq!(
        state(&shared).base.retained_native,
        state(&owned).base.retained_native
    );
}

#[test]
fn shared_original_reports_same_invalid_document_errors() {
    let (adapter, asset, _, _, _) = fixture();
    for bytes in [b"{".as_slice(), b"[]".as_slice(), b"null".as_slice()] {
        let borrowed = adapter.open_working_state(asset, bytes).err().unwrap();
        let shared = adapter
            .open_working_state_shared(asset, Arc::new(bytes.to_vec()))
            .err()
            .unwrap();
        assert_eq!(shared.code, borrowed.code);
        assert_eq!(shared.message, borrowed.message);
    }
}
